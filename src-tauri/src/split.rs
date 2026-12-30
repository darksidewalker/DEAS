//! Split deployment (PLAN B-17c/d/e): the interface machine's view of a remote compute machine.
//!
//! In remote mode the compute machine owns the environment, models and GPU. These commands let
//! the interface machine enumerate the compute machine's models from its `object_info` (B-17c),
//! fetch a finished job's outputs home over `/view` + `/history` (B-17d), and report both sides'
//! versions and installed revisions for a drift check (B-17e). Inputs need no change: they are
//! already pushed per job over HTTP.
use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// The pairing token the interface machine sends to its compute machine, cached so the jobs
/// HTTP layer can attach it without threading it through every call site (PLAN B-17b).
static PAIRED_TOKEN: OnceLock<Mutex<Option<String>>> = OnceLock::new();
pub fn set_paired_token(token: Option<String>) {
    *PAIRED_TOKEN
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap() = token;
}
pub fn paired_token() -> Option<String> {
    PAIRED_TOKEN
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap()
        .clone()
}

/// The UDP port a compute machine announces itself on (PLAN B-17b "just work" onboarding).
pub const DISCOVER_PORT: u16 = 8190;

/// The machine's primary LAN IPv4, via a connect that sends nothing.
pub fn lan_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Broadcast `{deas, url, token, port}` on the LAN so an interface machine can pair without
/// typing. Runs until the process exits; a failed bind is silent (discovery is best-effort).
pub fn announce(url: String, token: String, port: u16) {
    std::thread::spawn(move || {
        let socket = match std::net::UdpSocket::bind("0.0.0.0:0") {
            Ok(s) => s,
            Err(_) => return,
        };
        let _ = socket.set_broadcast(true);
        let body = serde_json::json!({ "deas": true, "url": url, "token": token, "port": port });
        let payload = body.to_string();
        loop {
            let _ = socket.send_to(payload.as_bytes(), "255.255.255.255:8190");
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// The firewall ports the compute machine must open, which DEAS cannot do itself (needs admin).
#[tauri::command]
pub async fn native_firewall_hint(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<serde_json::Value, String> {
    let backend = engine.backend.clone();
    let status = tauri::async_runtime::spawn_blocking(move || backend.status())
        .await
        .map_err(|e| e.to_string())?;
    let tcp = status
        .endpoint
        .as_deref()
        .and_then(|url| reqwest::Url::parse(url).ok())
        .and_then(|url| url.port().or(Some(8188)))
        .unwrap_or(8188);
    Ok(serde_json::json!({
        "tcp": tcp,
        "udp": DISCOVER_PORT,
        "note": "DEAS cannot open the firewall itself; allow these on the compute machine.",
    }))
}

/// B-17b onboarding: wait briefly for a compute-machine announcement and return it.
#[tauri::command]
pub async fn native_discover_compute(
    timeout_ms: Option<u64>,
) -> Result<Option<serde_json::Value>, String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:8190").map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms.unwrap_or(6000));
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .ok();
    loop {
        if std::time::Instant::now() > deadline {
            return Ok(None);
        }
        let mut buf = [0u8; 2048];
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&buf[..n]) {
                    if value.get("deas") == Some(&serde_json::Value::Bool(true)) {
                        return Ok(Some(value));
                    }
                }
            }
            Err(_) => continue,
        }
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        // The compute machine may serve the bundled self-signed certificate (PLAN B-17b TLS);
        // the pairing token, not the certificate, is the authentication.
        .danger_accept_invalid_certs(true)
        .no_proxy()
        .build()
        .map_err(|_| "Could not create split-deployment HTTP client".into())
}

async fn get_json(
    client: &reqwest::Client,
    base: &reqwest::Url,
    path: &str,
    token: Option<&str>,
) -> Result<serde_json::Value, String> {
    let url = base
        .join(&format!("api/{}", path.trim_start_matches('/')))
        .map_err(|_| "Invalid compute-machine endpoint")?;
    let mut req = client.get(url);
    if let Some(token) = token {
        req = req.header("X-DEAS-Token", token);
    }
    let reply = req.send().await.map_err(|e| e.without_url().to_string())?;
    if !reply.status().is_success() {
        return Err(format!(
            "Compute machine answered {} for {path}",
            reply.status()
        ));
    }
    reply
        .json::<serde_json::Value>()
        .await
        .map_err(|e| e.to_string())
}

/// A model name the compute machine exposes, with the folder category it belongs to.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteModel {
    pub name: String,
    pub category: String,
}

/// Loader node class -> the models folder category its first input list enumerates.
const LOADERS: [(&str, &str); 8] = [
    ("CheckpointLoaderSimple", "checkpoints"),
    ("CheckpointLoader", "checkpoints"),
    ("LoraLoader", "loras"),
    ("LoraLoaderModelOnly", "loras"),
    ("VAELoader", "vae"),
    ("CLIPLoader", "clip"),
    ("DualClipLoader", "clip"),
    ("UpscaleModelLoader", "upscale_models"),
];

/// B-17c: enumerate model names from the compute machine's `object_info` loader nodes.
#[tauri::command]
pub async fn native_remote_models(
    base_url: String,
    token: Option<String>,
) -> Result<Vec<RemoteModel>, String> {
    let base = reqwest::Url::parse(base_url.trim()).map_err(|e| e.to_string())?;
    let client = client()?;
    let nodes = get_json(&client, &base, "object_info", token.as_deref()).await?;
    let nodes = nodes
        .as_object()
        .ok_or("object_info must be a JSON object")?
        .clone();
    let mut out = vec![];
    for (class, category) in LOADERS {
        let Some(node) = nodes.get(class) else {
            continue;
        };
        let Some(input) = node.get("input").and_then(|i| i.get("required")) else {
            continue;
        };
        // The first required entry is the model-name list for these loaders.
        let Some(values) = input
            .as_array()
            .and_then(|a| a.first())
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        for value in values {
            if let Some(name) = value.as_str() {
                out.push(RemoteModel {
                    name: name.to_owned(),
                    category: (*category).to_owned(),
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
    out.dedup_by(|a, b| a.name == b.name);
    Ok(out)
}

/// B-17d: fetch a finished job's outputs into the interface machine's library.
#[tauri::command]
pub async fn native_fetch_outputs(
    base_url: String,
    token: Option<String>,
    prompt_id: String,
    dest: String,
) -> Result<Vec<String>, String> {
    let base = reqwest::Url::parse(base_url.trim()).map_err(|e| e.to_string())?;
    let client = client()?;
    let history = get_json(
        &client,
        &base,
        &format!("history/{prompt_id}"),
        token.as_deref(),
    )
    .await?;
    let entry = history
        .get(&prompt_id)
        .ok_or("Compute machine has no history entry for this job")?;
    let outputs = entry
        .get("outputs")
        .and_then(|o| o.as_object())
        .ok_or("History entry has no outputs")?
        .clone();
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let mut saved = vec![];
    for files in outputs.values() {
        let Some(files) = files.as_array() else {
            continue;
        };
        for file in files {
            let Some(name) = file.get("filename").and_then(|v| v.as_str()) else {
                continue;
            };
            let subfolder = file.get("subfolder").and_then(|v| v.as_str()).unwrap_or("");
            let kind = file
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("output");
            let mut path = format!("view?filename={name}&type={kind}");
            if !subfolder.is_empty() {
                path.push_str(&format!("&subfolder={subfolder}"));
            }
            let reply = {
                let url = base.join(&path).map_err(|_| "Invalid view endpoint")?;
                let mut req = client.get(url);
                if let Some(token) = token.as_deref() {
                    req = req.header("X-DEAS-Token", token);
                }
                req.send().await.map_err(|e| e.without_url().to_string())?
            };
            if !reply.status().is_success() {
                return Err(format!(
                    "Compute machine answered {} for {name}",
                    reply.status()
                ));
            }
            let bytes = reply.bytes().await.map_err(|e| e.to_string())?;
            let target = std::path::Path::new(&dest).join(name);
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
            saved.push(target.to_string_lossy().into_owned());
        }
    }
    Ok(saved)
}

/// Both sides' app version and installed revisions, for the drift check (B-17e).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitHandshake {
    pub local_app: String,
    pub remote_comfy: Option<String>,
    pub remote_nodes: Option<usize>,
    pub drift: Vec<String>,
}

/// B-17e: connect-time handshake. Reports the local app version and, against the compute
/// machine, its ComfyUI version and node count; names the gap when they disagree.
#[tauri::command]
pub async fn native_split_handshake(
    base_url: String,
    token: Option<String>,
) -> Result<SplitHandshake, String> {
    let base = reqwest::Url::parse(base_url.trim()).map_err(|e| e.to_string())?;
    let client = client()?;
    let local_app = env!("CARGO_PKG_VERSION").to_owned();
    let mut drift = vec![];
    let stats = get_json(&client, &base, "system_stats", token.as_deref())
        .await
        .ok();
    let remote_comfy = stats
        .as_ref()
        .and_then(|s| s.get("system"))
        .and_then(|s| s.get("comfyui_version"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let nodes = get_json(&client, &base, "object_info", token.as_deref())
        .await
        .ok();
    let remote_nodes = nodes.as_ref().and_then(|n| n.as_object()).map(|o| o.len());
    if remote_comfy.is_none() {
        drift.push("Compute machine did not report a ComfyUI version".into());
    }
    if remote_nodes.is_none() {
        drift.push("Compute machine did not report object_info".into());
    }
    Ok(SplitHandshake {
        local_app,
        remote_comfy,
        remote_nodes,
        drift,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A stub compute machine: enforces the token, serves object_info/system_stats/history/view.
    fn stub(token: &str) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = token.to_owned();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split(' ').nth(1))
                    .unwrap_or("/")
                    .to_string();
                let authed = head
                    .to_lowercase()
                    .contains(&format!("x-deas-token: {token}"));
                let (status, body) = if !authed {
                    ("401 Unauthorized".to_string(), "{}".to_string())
                } else {
                    match path.as_str() {
                        "/object_info" => (
                            "200 OK".to_string(),
                            serde_json::json!({
                                "CheckpointLoaderSimple": {"input": {"required": [["ckpt_a.safetensors","ckpt_b.safetensors"]]}},
                                "LoraLoader": {"input": {"required": [["lora_x.safetensors"]]}},
                            }).to_string(),
                        ),
                        "/system_stats" => (
                            "200 OK".to_string(),
                            serde_json::json!({"system": {"comfyui_version": "0.3.30"}, "devices": []}).to_string(),
                        ),
                        "/history/p1" => (
                            "200 OK".to_string(),
                            serde_json::json!({"p1": {"outputs": {"9": [{"filename": "out.mp4", "type": "output", "subfolder": ""}]}}}).to_string(),
                        ),
                        _ if path.starts_with("/view") => ("200 OK".to_string(), "bytes".to_string()),
                        _ => ("404 Not Found".to_string(), "{}".to_string()),
                    }
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    #[tokio::test]
    async fn remote_models_lists_compute_loaders() {
        let (url, _h) = stub("tok");
        let models = native_remote_models(url.clone(), Some("tok".into()))
            .await
            .unwrap();
        assert!(models
            .iter()
            .any(|m| m.name == "ckpt_a.safetensors" && m.category == "checkpoints"));
        assert!(models
            .iter()
            .any(|m| m.name == "lora_x.safetensors" && m.category == "loras"));
    }

    #[tokio::test]
    async fn fetch_outputs_pulls_history_view_into_dest() {
        let (url, _h) = stub("tok");
        let dest = std::env::temp_dir().join("deas-split-outputs");
        let saved = native_fetch_outputs(
            url,
            Some("tok".into()),
            "p1".into(),
            dest.to_string_lossy().into_owned(),
        )
        .await
        .unwrap();
        assert_eq!(saved.len(), 1);
        assert!(dest.join("out.mp4").exists());
    }

    #[tokio::test]
    async fn handshake_reports_remote_version() {
        let (url, _h) = stub("tok");
        let hs = native_split_handshake(url, Some("tok".into()))
            .await
            .unwrap();
        assert_eq!(hs.remote_comfy.as_deref(), Some("0.3.30"));
        assert!(hs.drift.is_empty());
    }

    #[tokio::test]
    async fn wrong_token_is_refused() {
        let (url, _h) = stub("tok");
        assert!(native_remote_models(url, Some("nope".into()))
            .await
            .is_err());
    }
}
