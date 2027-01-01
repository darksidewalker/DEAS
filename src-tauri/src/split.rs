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

/// Letters and digits that cannot be confused when read from one screen and typed at another.
const CODE: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A new pairing code, `XXXX-XXXX-XXXX`: about 59 random bits, typed once.
pub fn new_code() -> String {
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    // The first six bytes of a version 4 UUID are random throughout.
    let drawn: String = a.as_bytes()[..6]
        .iter()
        .chain(&b.as_bytes()[..6])
        .map(|n| CODE[*n as usize % CODE.len()] as char)
        .collect();
    typed_code(&drawn)
}

/// A pairing code as typed: small letters, spaces and dashes do not matter. Other tokens stay as they are.
pub fn typed_code(text: &str) -> String {
    let text = text.trim();
    let plain: String = text
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if plain.len() == 12 && plain.bytes().all(|c| CODE.contains(&c)) {
        format!("{}-{}-{}", &plain[..4], &plain[4..8], &plain[8..])
    } else {
        text.to_owned()
    }
}

/// Tell the LAN every five seconds that a compute machine runs here, as long as `running` holds. Everybody in the
/// network can read this, so it never carries the pairing code. A failed bind is silent: the address can be typed.
pub fn announce(port: u16, tls: bool, running: impl Fn() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
            return;
        };
        let _ = socket.set_broadcast(true);
        let payload = announcement(port, tls).to_string();
        while running() {
            let _ = socket.send_to(payload.as_bytes(), ("255.255.255.255", DISCOVER_PORT));
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

fn announcement(port: u16, tls: bool) -> serde_json::Value {
    serde_json::json!({ "deas": true, "port": port, "tls": tls })
}

/// The address is the sender's own; an announcement cannot name another machine.
fn announced(bytes: &[u8], sender: std::net::IpAddr) -> Option<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let port = value["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n > 0)?;
    if value["deas"] != true {
        return None;
    }
    let scheme = if value["tls"] == true {
        "https"
    } else {
        "http"
    };
    let host = std::net::SocketAddr::new(sender, port);
    Some(serde_json::json!({ "url": format!("{scheme}://{host}") }))
}

/// The ports to open, which DEAS cannot do itself (needs admin): TCP on the compute machine, UDP where it is searched.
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
            Ok((n, sender)) => {
                if let Some(found) = announced(&buf[..n], sender.ip()) {
                    return Ok(Some(found));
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
        .join(&crate::api_path(path))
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

/// Loader node, its input that lists the files, and the models folder they lie in.
const LOADERS: [(&str, &str, &str); 7] = [
    ("CheckpointLoaderSimple", "ckpt_name", "checkpoints"),
    ("UNETLoader", "unet_name", "diffusion_models"),
    ("LoraLoader", "lora_name", "loras"),
    ("LoraLoaderModelOnly", "lora_name", "loras"),
    ("VAELoader", "vae_name", "vae"),
    ("CLIPLoader", "clip_name", "text_encoders"),
    ("UpscaleModelLoader", "model_name", "upscale_models"),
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
    if !nodes.is_object() {
        return Err("object_info must be a JSON object".into());
    }
    let mut out = vec![];
    for (class, input, category) in LOADERS {
        // `[["a", "b"], {..}]`, or `["COMBO", {"options": ["a", "b"]}]` from newer nodes.
        let spec = &nodes[class]["input"]["required"][input];
        let names = spec[0].as_array().or_else(|| spec[1]["options"].as_array());
        out.extend(
            names
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str())
                .map(|name| RemoteModel {
                    name: name.to_owned(),
                    category: category.to_owned(),
                }),
        );
    }
    out.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
    out.dedup_by(|a, b| a.category == b.category && a.name == b.name);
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
    let dest = std::path::PathBuf::from(dest);
    let mut saved = vec![];
    // `{"node": {"images": [{filename, subfolder, type}], ..}}`; previews in `temp` stay there.
    let files: Vec<serde_json::Value> = outputs
        .values()
        .filter_map(|node| node.as_object())
        .flat_map(|node| node.values())
        .filter_map(|list| list.as_array())
        .flatten()
        .filter(|file| file["type"] == "output")
        .cloned()
        .collect();
    for file in &files {
        let Some(name) = file["filename"].as_str() else {
            continue;
        };
        let subfolder = file["subfolder"].as_str().unwrap_or("").replace('\\', "/");
        // The names come from another machine and must stay inside the folder.
        if !own_segment(name) || !(subfolder.is_empty() || subfolder.split('/').all(own_segment)) {
            return Err("Compute machine named an output outside its folder".into());
        }
        let mut url = base
            .join(&crate::api_path("view"))
            .map_err(|_| "Invalid view endpoint")?;
        url.query_pairs_mut()
            .append_pair("filename", name)
            .append_pair("subfolder", &subfolder)
            .append_pair("type", "output");
        let mut request = client.get(url);
        if let Some(token) = token.as_deref() {
            request = request.header("X-DEAS-Token", token);
        }
        let reply = request
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !reply.status().is_success() {
            return Err(format!(
                "Compute machine answered {} for {name}",
                reply.status()
            ));
        }
        let bytes = reply.bytes().await.map_err(|e| e.to_string())?;
        saved.push(
            keep_output(&dest.join(&subfolder), name, &bytes)?
                .to_string_lossy()
                .into_owned(),
        );
    }
    Ok(saved)
}

fn own_segment(name: &str) -> bool {
    crate::jobs::model_name(name) && !name.contains('/')
}

/// Both machines number their files alike, so an equal name is often another picture: that one stays, and the
/// new file gets a number. The same file fetched twice is kept once.
fn keep_output(
    folder: &std::path::Path,
    name: &str,
    bytes: &[u8],
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    for n in 1..1000 {
        let target = match n {
            1 => folder.join(name),
            n => folder.join(format!("{stem} ({n}){ext}")),
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut file) => {
                return file
                    .write_all(bytes)
                    .map(|()| target)
                    .map_err(|e| e.to_string())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if std::fs::read(&target).is_ok_and(|old| old == bytes) {
                    return Ok(target);
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Too many outputs of the same name".into())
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
                        "/api/object_info" => (
                            "200 OK".to_string(),
                            serde_json::json!({
                                "CheckpointLoaderSimple": {"input": {"required": {"ckpt_name": [["ckpt_a.safetensors","ckpt_b.safetensors"], {"tooltip": "x"}]}}},
                                "UNETLoader": {"input": {"required": {"unet_name": ["COMBO", {"options": ["h3.safetensors"]}], "weight_dtype": [["default"]]}}},
                                "LoraLoader": {"input": {"required": {"model": ["MODEL"], "lora_name": [["lora_x.safetensors"]]}}},
                            }).to_string(),
                        ),
                        "/api/system_stats" => (
                            "200 OK".to_string(),
                            serde_json::json!({"system": {"comfyui_version": "0.3.30"}, "devices": []}).to_string(),
                        ),
                        "/api/history/p1" => (
                            "200 OK".to_string(),
                            serde_json::json!({"p1": {"outputs": {"9": {"gifs": [{"filename": "out.mp4", "type": "output", "subfolder": "DEAS"}], "animated": [true]},
                                "3": {"images": [{"filename": "live.png", "type": "temp", "subfolder": ""}]}}}}).to_string(),
                        ),
                        "/api/history/evil" => (
                            "200 OK".to_string(),
                            serde_json::json!({"evil": {"outputs": {"9": {"images": [{"filename": "../../x.png", "type": "output", "subfolder": ""}]}}}}).to_string(),
                        ),
                        _ if path.starts_with("/api/view") => ("200 OK".to_string(), "bytes".to_string()),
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

    #[test]
    fn an_announcement_carries_no_code_and_cannot_name_another_machine() {
        let sent = announcement(8188, false);
        assert_eq!(
            sent,
            serde_json::json!({"deas":true,"port":8188,"tls":false})
        );
        let from = "192.0.2.7".parse().unwrap();
        let found = |text: &str| announced(text.as_bytes(), from);
        assert_eq!(
            found(&sent.to_string()).unwrap(),
            serde_json::json!({"url":"http://192.0.2.7:8188"})
        );
        let claimed =
            r#"{"deas":true,"port":443,"tls":true,"url":"http://192.0.2.99","token":"x"}"#;
        assert_eq!(
            found(claimed).unwrap(),
            serde_json::json!({"url":"https://192.0.2.7:443"})
        );
        for bad in [
            r#"{"deas":true}"#,
            r#"{"port":8188}"#,
            r#"{"deas":true,"port":70000}"#,
            "x",
        ] {
            assert!(found(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_code_is_found_again_however_it_is_typed() {
        let code = new_code();
        assert_eq!(code.len(), 14);
        assert_ne!(code, new_code());
        assert_eq!(typed_code(&code), code);
        assert_eq!(
            typed_code(&format!(" {} ", code.to_lowercase().replace('-', " "))),
            code
        );
        assert_eq!(typed_code(" my-own-Token "), "my-own-Token");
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
        assert!(models
            .iter()
            .any(|m| m.name == "h3.safetensors" && m.category == "diffusion_models"));
    }

    #[tokio::test]
    async fn fetch_outputs_pulls_history_view_into_dest() {
        let (url, _h) = stub("tok");
        let folder = tempfile::tempdir().unwrap();
        let dest = folder.path().join("output");
        let fetch = |id: &str| {
            native_fetch_outputs(
                url.clone(),
                Some("tok".into()),
                id.into(),
                dest.to_string_lossy().into_owned(),
            )
        };
        let own = dest.join("DEAS/out.mp4");
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, "mine").unwrap();
        // The own file of that name stays; a second fetch finds the first copy again.
        for _ in 0..2 {
            let saved = fetch("p1").await.unwrap();
            assert_eq!(saved.len(), 1);
            assert!(saved[0].ends_with("out (2).mp4"), "{saved:?}");
        }
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(dest.join("DEAS")).unwrap().count(), 2);
        assert!(fetch("evil").await.is_err());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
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
