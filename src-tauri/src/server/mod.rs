//! DEAS over the network (PLAN B-01b, project rules §11). Off unless someone starts
//! `deas-server`; the desktop build does not contain it.
mod commands;
mod dialogs;
mod events;
mod files;
mod http;
pub mod login;
mod login_page;
pub mod paths;
mod secrets;
pub mod setup;
pub mod shared;
pub mod web;

use http::Peer;
pub use http::Server;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::net::TcpListener;
use tokio_rustls::{rustls, TlsAcceptor};

const MAX_CONNECTIONS: usize = 256;
/// So that one address cannot take all places. A browser opens six.
const MAX_PER_ADDRESS: usize = 64;
const HANDSHAKE: Duration = Duration::from_secs(10);
const HEADERS: Duration = Duration::from_secs(15);

/// Reads the certificate chain and its key; renewing them needs a restart.
pub fn tls(certificate: &Path, key: &Path) -> Result<TlsAcceptor, String> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let read = |what: &str, path: &Path| format!("Cannot read the {what} {}", path.display());
    let chain = CertificateDer::pem_file_iter(certificate)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|_| read("certificate", certificate))?;
    let private = PrivateKeyDer::from_pem_file(key).map_err(|_| read("certificate key", key))?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| "HTTPS is unavailable")?
        .with_no_client_auth()
        .with_single_cert(chain, private)
        .map_err(|error| format!("The certificate cannot be used: {error}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// Removes what earlier runs left behind.
pub fn clean_uploads(approved: &paths::Approved) {
    files::clean(&approved.uploads(), Duration::ZERO);
}

/// Open connections by address; an IPv6 customer owns a whole /64, so that counts as one.
#[derive(Clone, Default)]
struct Places(Arc<Mutex<HashMap<IpAddr, usize>>>);
struct Place(Places, IpAddr);
impl Places {
    fn take(&self, peer: IpAddr) -> Option<Place> {
        let owner = match peer.to_canonical() {
            IpAddr::V6(v6) => IpAddr::V6((v6.to_bits() >> 64 << 64).into()),
            v4 => v4,
        };
        let mut open = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let count = open.entry(owner).or_default();
        if *count >= MAX_PER_ADDRESS {
            return None;
        }
        *count += 1;
        Some(Place(self.clone(), owner))
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self.0 .0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = open.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.1);
            }
        }
    }
}

/// Serves until the process ends.
pub async fn serve(server: Server, listener: TcpListener, tls: Option<TlsAcceptor>) {
    let router = server.router();
    let connections = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    // Without HTTPS of its own the server sits behind a proxy or a tunnel: all come from one address.
    let places = tls.is_some().then(Places::default);
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(connection) => connection,
            Err(_) => {
                // Out of file handles, for example: wait instead of spinning.
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&connections).try_acquire_owned() else {
            continue;
        };
        let place = match places.as_ref().map(|places| places.take(peer.ip())) {
            Some(None) => continue,
            place => place.flatten(),
        };
        let router = router.clone().layer(axum::Extension(Peer(peer.ip())));
        let tls = tls.clone();
        tokio::spawn(async move {
            let _held = (permit, place);
            match tls {
                None => connection(stream, router).await,
                Some(tls) => {
                    if let Ok(Ok(stream)) =
                        tokio::time::timeout(HANDSHAKE, tls.accept(stream)).await
                    {
                        connection(stream, router).await;
                    }
                }
            }
        });
    }
}

async fn connection<S>(stream: S, router: axum::Router)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(HEADERS)
        .max_buf_size(64 * 1024)
        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(router))
        .await;
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn one_address_cannot_take_all_places() {
        let places = Places::default();
        let from = |address: &str| places.take(address.parse().unwrap());
        let mut held: Vec<_> = (0..MAX_PER_ADDRESS)
            .map(|n| from(&format!("2001:db8::{n:x}")).unwrap())
            .collect();
        assert!(from("2001:db8::ffff").is_none());
        assert!(from("2001:db8:0:1::1").is_some());
        assert!(from("192.0.2.1").is_some());
        held.pop();
        assert!(from("2001:db8::ffff").is_some());
        drop(held);
        assert!(places.0.lock().unwrap().is_empty());
        // The same IPv4 address, seen by a socket that accepts both kinds.
        let _held: Vec<_> = (0..MAX_PER_ADDRESS).map(|_| from("192.0.2.1")).collect();
        assert!(from("::ffff:192.0.2.1").is_none());
    }
}
#[cfg(test)]
mod tests;
