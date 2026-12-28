//! DEAS over the network (PLAN B-01b, project rules §11). Off unless someone starts
//! `deas-server`; the desktop build does not contain it.
mod commands;
mod events;
mod files;
mod http;
pub mod login;
pub mod paths;
pub mod setup;

use http::{Peer, Server};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::net::TcpListener;
use tokio_rustls::{rustls, TlsAcceptor};

const MAX_CONNECTIONS: usize = 256;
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

/// Serves until the process ends.
pub async fn serve(
    app: deas_headless::AppHandle,
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    site: setup::Site,
    login: login::Login,
    approved: paths::Approved,
) {
    let router = Server::new(app, site, login, approved).router();
    let connections = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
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
        let router = router.clone().layer(axum::Extension(Peer(peer.ip())));
        let tls = tls.clone();
        tokio::spawn(async move {
            let _permit = permit;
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
mod tests;
