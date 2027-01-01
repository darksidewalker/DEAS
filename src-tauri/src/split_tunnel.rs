//! The way to a paired compute machine (PLAN B-17): a listener on this machine's loopback address that passes every
//! request on and adds the pairing code. Jobs, previews, live progress, uploads and the Comfy view all talk to it like to
//! a backend of this machine, so the code is known in one place only and never reaches the interface.
//!
//! Because the tunnel opens the door by itself, it refuses what a backend of this machine refuses: other websites
//! (`origin_guard.py` holds the same rules).
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{copy_bidirectional, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const HEAD_LIMIT: usize = 64 * 1024;
const APP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];
const APP_READS: [&str; 3] = ["/", "/view", "/api/view"];

struct Tunnel {
    url: String,
    token: Option<String>,
    endpoint: String,
    /// Another number for every tunnel, so that a Stop never crosses over to a new one.
    epoch: u64,
    task: tokio::task::JoinHandle<()>,
}
static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static OPEN: Mutex<Option<Tunnel>> = Mutex::new(None);

struct Target {
    host: String,
    port: u16,
    /// `Host` header of the compute machine.
    authority: String,
    token: Option<String>,
}

fn target(url: &str, token: Option<&str>) -> Result<Target, String> {
    let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    let host = url.host_str().ok_or("The address has no host")?.to_owned();
    let port = url
        .port_or_known_default()
        .ok_or("The address has no port")?;
    Ok(Target {
        authority: format!("{host}:{port}"),
        host: host.trim_matches(['[', ']']).to_owned(),
        port,
        token: token.map(str::to_owned),
    })
}

/// Open the tunnel to `url`, or keep the one that is open to it. Returns its address on this machine.
pub fn open(url: &str, token: Option<&str>) -> Result<String, String> {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tunnel) = open.as_ref() {
        if tunnel.url == url && tunnel.token.as_deref() == token && !tunnel.task.is_finished() {
            return Ok(tunnel.endpoint.clone());
        }
    }
    let target = Arc::new(target(url, token)?);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let endpoint = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let task = runtime().spawn(async move {
        let Ok(listener) = TcpListener::from_std(listener) else {
            return;
        };
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(pass(stream, target.clone()));
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    });
    if let Some(old) = open.replace(Tunnel {
        url: url.to_owned(),
        token: token.map(str::to_owned),
        endpoint: endpoint.clone(),
        epoch: EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        task,
    }) {
        old.task.abort();
    }
    Ok(endpoint)
}

/// The number of the open tunnel when `base` is its address: jobs sent there belong to this DEAS and may be stopped.
pub fn epoch(base: &reqwest::Url) -> Option<u64> {
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.as_ref()
        .filter(|tunnel| !tunnel.task.is_finished())
        .filter(|tunnel| reqwest::Url::parse(&tunnel.endpoint).ok().as_ref() == Some(base))
        .map(|tunnel| tunnel.epoch)
}

pub fn close() {
    if let Some(old) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).take() {
        old.task.abort();
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tunnel runtime")
    })
}

async fn pass(mut client: TcpStream, target: Arc<Target>) {
    let _ = client.set_nodelay(true);
    let head = tokio::time::timeout(Duration::from_secs(20), read_head(&mut client)).await;
    let Ok(Some((head, rest))) = head else {
        return;
    };
    let forwarded = match forward_head(&head, &target) {
        Ok(text) => text,
        Err(status) => return answer(&mut client, status).await,
    };
    let Ok(mut server) = connect(&target).await else {
        return answer(&mut client, "502 Bad Gateway").await;
    };
    if server.write_all(forwarded.as_bytes()).await.is_ok() && server.write_all(&rest).await.is_ok()
    {
        let _ = server.flush().await;
        let _ = copy_bidirectional(&mut client, &mut server).await;
    }
}

async fn answer(client: &mut TcpStream, status: &str) {
    let text = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = client.write_all(text.as_bytes()).await;
    let _ = client.shutdown().await;
}

async fn read_head(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut bytes = Vec::with_capacity(4096);
    loop {
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = bytes.split_off(end + 4);
            bytes.truncate(end);
            return Some((String::from_utf8(bytes).ok()?, rest));
        }
        if bytes.len() > HEAD_LIMIT || stream.read_buf(&mut bytes).await.ok()? == 0 {
            return None;
        }
    }
}

/// The request line and headers for the compute machine, or the status that refuses them.
fn forward_head(head: &str, target: &Target) -> Result<String, &'static str> {
    const BAD: &str = "400 Bad Request";
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or(BAD)?;
    let mut parts = first.split(' ');
    let (method, path) = (parts.next().ok_or(BAD)?, parts.next().ok_or(BAD)?);
    let headers: Vec<(&str, &str)> = lines
        .map(|line| line.split_once(':').map(|(n, v)| (n, v.trim())).ok_or(BAD))
        .collect::<Result<_, _>>()?;
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    };
    if !allowed(method, path.split('?').next().unwrap_or(path), header) {
        return Err("403 Forbidden");
    }
    let upgrade = header("upgrade").is_some();
    let mut out = format!("{first}\r\nHost: {}\r\n", target.authority);
    for (name, value) in &headers {
        let drop = ["host", "origin", "x-deas-token"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
            || (!upgrade && name.eq_ignore_ascii_case("connection"));
        if !drop {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if let Some(token) = &target.token {
        out.push_str(&format!("X-DEAS-Token: {token}\r\n"));
    }
    // One request per connection, so that every request passes this check and gets the code.
    if !upgrade {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    Ok(out)
}

/// The rules of `origin_guard.py` for a backend of this machine.
fn allowed<'a>(method: &str, path: &str, header: impl Fn(&str) -> Option<&'a str>) -> bool {
    let Some(host) = header("host") else {
        return false;
    };
    let loopback = reqwest::Url::parse(&format!("http://{host}"))
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| ["127.0.0.1", "localhost", "[::1]"].contains(&h.as_str()));
    let read = matches!(method, "GET" | "HEAD");
    if !loopback {
        return false;
    }
    if let Some(origin) = header("origin") {
        return APP_ORIGINS.contains(&origin)
            || origin.eq_ignore_ascii_case(&format!("http://{host}"))
            || (read && origin == "null");
    }
    !matches!(header("sec-fetch-site"), Some("cross-site" | "same-site"))
        || (read && APP_READS.contains(&path))
}

async fn connect(target: &Target) -> Result<TcpStream, String> {
    let address = (target.host.as_str(), target.port);
    let tcp = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(address))
        .await
        .map_err(|_| "timeout")?
        .map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn plain(token: &str) -> Target {
        target("http://192.0.2.7:8188", Some(token)).unwrap()
    }

    #[test]
    fn the_code_is_added_and_one_from_outside_is_dropped() {
        let head = "POST /api/prompt?x=1 HTTP/1.1\r\nHost: 127.0.0.1:5\r\nOrigin: tauri://localhost\r\nX-DEAS-Token: no\r\nConnection: keep-alive\r\nContent-Length: 2";
        let sent = forward_head(head, &plain("CODE")).unwrap();
        assert!(sent.starts_with("POST /api/prompt?x=1 HTTP/1.1\r\nHost: 192.0.2.7:8188\r\n"));
        assert!(sent.contains("X-DEAS-Token: CODE\r\nConnection: close\r\n\r\n"));
        assert!(sent.contains("Content-Length: 2") && !sent.contains("no\r\n"));
        assert!(!sent.contains("keep-alive") && !sent.contains("Origin"));
        let live =
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:5\r\nConnection: Upgrade\r\nUpgrade: websocket";
        let sent = forward_head(live, &plain("CODE")).unwrap();
        assert!(sent.contains("Connection: Upgrade") && !sent.contains("close"));
    }

    #[test]
    fn other_websites_are_refused() {
        let ask = |line: &str, more: &str| {
            forward_head(&format!("{line} HTTP/1.1\r\n{more}"), &plain("C")).is_ok()
        };
        let local = "Host: 127.0.0.1:5";
        assert!(ask("GET /api/queue", local));
        assert!(ask(
            "GET /view?a=b",
            &format!("{local}\r\nSec-Fetch-Site: cross-site")
        ));
        assert!(!ask("GET /api/queue", "Host: evil.example"));
        assert!(!ask("GET /api/queue", "Accept: */*"));
        assert!(!ask(
            "POST /api/prompt",
            &format!("{local}\r\nOrigin: https://evil.example")
        ));
        assert!(!ask(
            "POST /api/prompt",
            &format!("{local}\r\nOrigin: null")
        ));
        assert!(!ask(
            "POST /api/prompt",
            &format!("{local}\r\nSec-Fetch-Site: cross-site")
        ));
    }

    #[test]
    fn requests_and_upgraded_connections_reach_the_machine_through_the_tunnel() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                if head.contains("Upgrade: websocket") {
                    stream
                        .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                        .unwrap();
                    let n = stream.read(&mut buf).unwrap();
                    stream.write_all(&buf[..n]).unwrap();
                } else {
                    let ok = head.contains("X-DEAS-Token: CODE");
                    write!(
                        stream,
                        "HTTP/1.1 {}\r\nContent-Length: 2\r\n\r\nhi",
                        if ok { "200 OK" } else { "401 No" }
                    )
                    .unwrap();
                }
            }
        });
        let endpoint = open(&url, Some("CODE")).unwrap();
        assert_eq!(open(&url, Some("CODE")).unwrap(), endpoint);
        // Jobs sent through it may be stopped; no other address gets that right.
        let base = reqwest::Url::parse(&endpoint).unwrap();
        assert!(epoch(&base).is_some());
        assert!(epoch(&reqwest::Url::parse("http://127.0.0.1:1/").unwrap()).is_none());
        let address = endpoint.trim_start_matches("http://").to_owned();
        let talk = |text: &str, more: Option<&[u8]>| {
            let mut s = std::net::TcpStream::connect(&address).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s.write_all(text.as_bytes()).unwrap();
            let mut buf = [0u8; 512];
            let n = s.read(&mut buf).unwrap();
            let mut got = String::from_utf8_lossy(&buf[..n]).into_owned();
            if let Some(more) = more {
                s.write_all(more).unwrap();
                let n = s.read(&mut buf).unwrap();
                got.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            got
        };
        let host = format!("Host: {address}\r\n");
        assert!(talk(&format!("GET / HTTP/1.1\r\n{host}\r\n"), None).starts_with("HTTP/1.1 200"));
        let live =
            format!("GET /ws HTTP/1.1\r\n{host}Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n");
        assert!(talk(&live, Some(b"frame")).ends_with("frame"));
        assert!(talk(
            &format!("GET / HTTP/1.1\r\n{host}Origin: https://evil.example\r\n\r\n"),
            None
        )
        .starts_with("HTTP/1.1 403"));
        close();
    }
}
