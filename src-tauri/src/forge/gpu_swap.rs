//! One GPU, two models. Most people run the chat LLM and ComfyUI on the same card, and
//! neither lets go on its own: the LLM server keeps the writer loaded (Ollama for five
//! minutes by default) and ComfyUI keeps the last checkpoint cached. So a chat render
//! first asks the LLM server to unload, and a chat answer first frees an idle ComfyUI
//! when the LLM would not fit beside it. The server loads the model again on the next
//! request by itself.
//!
//! Whether the LLM is on *this* PC is measured, never guessed from the address: a
//! loopback URL can be a tunnel to another machine. The local card has to hold at least
//! the model's size before anything is unloaded, and the unload has to show up as freed
//! memory here; a server that does not is remembered as remote and left alone.

use crate::llm::{LlmConfig, Provider};
use reqwest::Client;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

/// Unknown model size (llama-swap does not report one): the smallest LLM worth unloading.
const UNKNOWN_SIZE: u64 = 3 << 30;
/// How long an unload may take to show up on the card.
const SETTLE: Duration = Duration::from_secs(12);

/// Servers whose unload freed nothing here: they run on another machine.
static REMOTE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// The model this app unloaded last, so the next answer can say it is loading again.
static UNLOADED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ollama,
    LlamaSwap,
    Basalt,
}

#[derive(Debug, Clone, PartialEq)]
struct Loaded {
    kind: Kind,
    /// (model name, bytes in VRAM if the server says).
    models: Vec<(String, Option<u64>)>,
    /// True while Basalt reports any engine as `loading`: the card is NOT free yet,
    /// even though no entry reads `loaded` yet. Only the Basalt arm ever sets this.
    loading: bool,
}

impl Loaded {
    fn size(&self) -> u64 {
        self.models
            .iter()
            .map(|(_, b)| b.unwrap_or(UNKNOWN_SIZE))
            .sum()
    }
}

/// What a chat render's make-room step did, for the Logs and the page.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Freed {
    pub unloaded: Vec<String>,
    pub freed_bytes: u64,
    /// Why nothing was unloaded, when nothing was.
    pub skipped: Option<String>,
}

pub(super) fn base(config: &LlmConfig) -> String {
    let b = config.base_url.trim().trim_end_matches('/');
    b.strip_suffix("/v1").unwrap_or(b).to_string()
}

fn remote(base: &str) -> bool {
    REMOTE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|s| s.contains(base))
}

pub(super) fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

/// A model name as one path of llama-swap's (its slashes stay).
pub(super) fn in_path(model: &str) -> String {
    model
        .replace('%', "%25")
        .replace('?', "%3F")
        .replace('#', "%23")
}

pub(super) fn with_key(r: reqwest::RequestBuilder, config: &LlmConfig) -> reqwest::RequestBuilder {
    if config.api_key.trim().is_empty() {
        r
    } else {
        r.bearer_auth(config.api_key.trim())
    }
}

/// Ollama's `/api/ps`, llama-swap's `/running` or a Basalt-style `/v1/models` with
/// `status.value` entries; anything else cannot say what it holds.
fn parse_loaded(kind: Kind, body: &Value) -> Option<Loaded> {
    match kind {
        Kind::Ollama => Some(Loaded {
            kind,
            models: body["models"]
                .as_array()?
                .iter()
                .filter_map(|m| {
                    let vram = m["size_vram"].as_u64();
                    // A model held in system RAM only is not in the way of the card.
                    let name = m["name"].as_str()?.to_string();
                    (vram != Some(0)).then_some((name, vram))
                })
                .collect(),
            loading: false,
        }),
        Kind::LlamaSwap => Some(Loaded {
            kind,
            models: body["running"]
                .as_array()?
                .iter()
                .filter_map(|m| Some((m["model"].as_str()?.to_string(), None)))
                .collect(),
            loading: false,
        }),
        Kind::Basalt => {
            let entries = body["data"].as_array()?;
            // The kind only matches when at least one entry carries a status object with a
            // string value; otherwise this is not a Basalt-style server.
            if !entries
                .iter()
                .any(|m| m["status"]["value"].as_str().is_some())
            {
                return None;
            }
            // Basalt reports `loading` while the engine boots: a mid-load server then
            // yields an EMPTY `models` list that would read as "nothing loaded". The
            // flag keeps that transient honest so the gate settles instead of skipping.
            let loading = entries
                .iter()
                .any(|m| m["status"]["value"].as_str() == Some("loading"));
            Some(Loaded {
                kind,
                models: entries
                    .iter()
                    .filter(|m| m["status"]["value"].as_str() == Some("loaded"))
                    .filter_map(|m| Some((m["id"].as_str()?.to_string(), None)))
                    .collect(),
                loading,
            })
        }
    }
}

async fn loaded(client: &Client, config: &LlmConfig) -> Option<Loaded> {
    let base = base(config);
    let order: &[Kind] = if config.provider == Provider::Ollama {
        &[Kind::Ollama]
    } else {
        &[Kind::LlamaSwap, Kind::Ollama, Kind::Basalt]
    };
    for &kind in order {
        let path = match kind {
            Kind::Ollama => "/api/ps",
            Kind::LlamaSwap => "/running",
            Kind::Basalt => "/v1/models",
        };
        let Ok(r) = with_key(client.get(format!("{base}{path}")), config)
            .send()
            .await
        else {
            continue;
        };
        if !r.status().is_success() {
            continue;
        }
        if let Some(found) = r
            .json::<Value>()
            .await
            .ok()
            .and_then(|b| parse_loaded(kind, &b))
        {
            return Some(found);
        }
    }
    None
}

async fn unload(client: &Client, config: &LlmConfig, kind: Kind, model: &str) -> bool {
    let base = base(config);
    let request = match kind {
        Kind::Ollama => client
            .post(format!("{base}/api/generate"))
            .json(&json!({ "model": model, "keep_alive": 0 })),
        Kind::LlamaSwap => client.post(format!("{base}/api/models/unload/{}", in_path(model))),
        // Basalt unloads the engine as a whole: no model name in the path. It wants a
        // JSON content type even for an empty body (Basalt 415s without it).
        Kind::Basalt => client
            .post(format!("{base}/unload"))
            .header("content-type", "application/json")
            .body("{}"),
    };
    with_key(request, config)
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// VRAM used on this PC's first card, in bytes.
async fn used_here() -> Option<u64> {
    crate::monitoring::sample(None)
        .await
        .gpus
        .first()
        .and_then(|g| g.memory_used)
}

/// Before a chat render: unload the chat LLM if it sits on this PC's card.
pub async fn free_llm(config: &LlmConfig) -> Freed {
    free_llm_with(config, SETTLE, used_here).await
}

async fn free_llm_with<F, S>(config: &LlmConfig, settle: Duration, mut used: S) -> Freed
where
    F: std::future::Future<Output = Option<u64>>,
    S: FnMut() -> F,
{
    let skip = |why: &str| Freed {
        skipped: Some(why.into()),
        ..Default::default()
    };
    if config.provider == Provider::Local {
        // DEAS's own runner loads, answers and exits: nothing stays on the card.
        return skip("local runner holds nothing");
    }
    let server = base(config);
    if remote(&server) {
        return skip("LLM server runs on another machine");
    }
    let Ok(client) = client() else {
        return skip("no HTTP client");
    };
    let Some(found) = loaded(&client, config).await else {
        return skip("server cannot report loaded models");
    };
    // Basalt reports `loading` while the engine boots: an empty `models` list then would
    // read as "nothing loaded" while the card is filling. Settle instead — poll until the
    // engine shows up loaded, or the settle budget expires. On expiry: genuinely nothing
    // loaded anymore is the honest skip; still loading is the unload body anyway (the
    // engine is coming — unloading it mid-load is the point), reading whatever models the
    // last poll gave. The chat path shares this seam, so a chat render during the
    // transient waits up to `settle` instead of skipping instantly — the card is not free.
    let found = if found.loading {
        let deadline = tokio::time::Instant::now() + settle;
        // The last reading of the transient: what the unload body runs on if the budget
        // expires while the engine is still coming. Seeded with the loading reading so a
        // probe that never succeeds still leaves an honest body to fall through on.
        let mut found = found;
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let Some(now) = loaded(&client, config).await else {
                // The deadline is checked independently of the probe: a server that stops
                // answering during the transient exits the loop on expiry, never hangs the
                // gate. The probe's failure must not skip the budget.
                if tokio::time::Instant::now() >= deadline {
                    break;
                }
                continue;
            };
            if !now.models.is_empty() {
                found = now;
                break;
            }
            if !now.loading {
                return skip("no model loaded");
            }
            found = now;
            if tokio::time::Instant::now() >= deadline {
                break;
            }
        }
        found
    } else {
        if found.models.is_empty() {
            return skip("no model loaded");
        }
        found
    };
    let Some(before) = used().await else {
        return skip("no GPU telemetry on this PC");
    };
    let size = found.size();
    if before < size {
        // The card here holds less than the model: it cannot be on this card.
        return skip("loaded model is not on this PC's GPU");
    }
    let mut unloaded = vec![];
    for (name, _) in &found.models {
        if unload(&client, config, found.kind, name).await {
            unloaded.push(name.clone());
        }
    }
    if unloaded.is_empty() {
        return skip("server refused the unload");
    }
    let deadline = tokio::time::Instant::now() + settle;
    let mut freed = 0;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(400)).await;
        if let Some(now) = used().await {
            freed = before.saturating_sub(now);
            if freed >= size / 2 {
                break;
            }
        }
    }
    if freed < size / 2 {
        REMOTE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashSet::new)
            .insert(server);
        crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: Chat: the LLM server unloaded its model but no GPU memory came free on this PC; it runs elsewhere and is left loaded from now on",
        );
        return Freed {
            unloaded,
            freed_bytes: freed,
            skipped: Some("LLM server runs on another machine".into()),
        };
    }
    *UNLOADED.lock().unwrap_or_else(|e| e.into_inner()) = unloaded.first().cloned();
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "INFO: Chat: unloaded the chat LLM to make room for the picture ({:.1} GB freed); it loads again with the next message",
            freed as f64 / (1u64 << 30) as f64
        ),
    );
    Freed {
        unloaded,
        freed_bytes: freed,
        skipped: None,
    }
}

/// True once after a chat render unloaded the LLM: the next answer starts with a load.
pub fn take_reloading() -> bool {
    UNLOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .is_some()
}

/// The model this app last unloaded, taken once: whoever takes it owns bringing it back
/// (the reload leg here, or the next chat answer through [`take_reloading`]).
pub(crate) fn take_unloaded() -> Option<String> {
    UNLOADED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// How long a reload may take: a cold model load is minutes, not seconds, and the leg
/// runs behind the render's completion.
const RELOAD_POLL: Duration = Duration::from_secs(120);
/// The gap between two readings while waiting for the model to come back.
const RELOAD_STEP: Duration = Duration::from_secs(4);
/// A chained run (refine, sound, the next movie scene) is submitted right after the one
/// that finished: give it a moment to show up in the queue before giving the card away.
const RELOAD_GRACE: Duration = Duration::from_secs(3);

/// Does ComfyUI still have work? The reload would then compete with a render for the card.
async fn render_queue_busy(client: &Client, backend: &reqwest::Url) -> bool {
    let Ok(url) = backend.join("queue") else {
        return false;
    };
    let Ok(answer) = client.get(url).send().await else {
        return false;
    };
    let queue: Value = answer.json().await.unwrap_or_default();
    ["queue_running", "queue_pending"]
        .iter()
        .any(|key| queue[*key].as_array().is_some_and(|jobs| !jobs.is_empty()))
}

/// Ask the server for `model` again. Ollama and Basalt answer when it is loaded, so the
/// request outlives the short client timeout: hanging up would cancel an Ollama load.
async fn load(client: &Client, config: &LlmConfig, kind: Kind, model: &str) -> bool {
    let base = base(config);
    let request = match kind {
        Kind::Ollama => client
            .post(format!("{base}/api/generate"))
            .json(&json!({ "model": model })),
        // llama-swap starts a model for any request passed through to it.
        Kind::LlamaSwap => client.get(format!(
            "{base}/upstream/{}/health",
            model
                .replace('%', "%25")
                .replace('?', "%3F")
                .replace('#', "%23")
        )),
        Kind::Basalt => client
            .post(format!("{base}/load"))
            .header("content-type", "application/json")
            .body("{}"),
    };
    with_key(request, config)
        .timeout(RELOAD_POLL)
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

/// After an in-app render: load back the chat LLM this app unloaded, and only that one - a
/// server that was idle before the render stays idle. While ComfyUI still has work nothing
/// happens and the model stays remembered for the last render's own call. Never a fault.
pub async fn reload_llm(config: &LlmConfig, backend: &reqwest::Url) -> bool {
    let say = |text: &str| {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("INFO: llm-cycle: {text}"),
        );
    };
    if config.provider == Provider::Local || remote(&base(config)) {
        return false;
    }
    let armed = || UNLOADED.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if !armed() {
        return false;
    }
    let Ok(client) = client() else {
        return false;
    };
    tokio::time::sleep(RELOAD_GRACE).await;
    if render_queue_busy(&client, backend).await {
        say("the LLM stays unloaded: more renders are waiting");
        return false;
    }
    let Some(model) = take_unloaded() else {
        return false;
    };
    let Some(found) = loaded(&client, config).await else {
        say("the LLM was not loaded back: the server does not answer");
        return false;
    };
    let holds = |found: &Loaded| found.models.iter().any(|(name, _)| *name == model);
    if holds(&found) {
        return true;
    }
    let deadline = tokio::time::Instant::now() + RELOAD_POLL;
    if load(&client, config, found.kind, &model).await {
        loop {
            if loaded(&client, config).await.is_some_and(|f| holds(&f)) {
                say("reloaded the LLM after the render");
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(RELOAD_STEP).await;
        }
    }
    say("the LLM did not come back after the render; the next answer loads it");
    false
}

/// Before a chat answer on a local LLM server: let DEAS's own ComfyUI release an idle
/// checkpoint if the model would not fit beside it. Best effort; never blocks the answer.
pub async fn make_room_for_llm(config: &LlmConfig, model: &str) {
    // Only Ollama says how big a model is before loading it.
    if config.provider != Provider::Ollama || remote(&base(config)) {
        return;
    }
    let Some(need) = model_size(config, model).await else {
        return;
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let result = tokio::task::spawn_blocking(move || {
        crate::resources::admit(
            crate::resources::Need {
                ram_bytes: 0,
                vram_bytes: need,
                device_index: Some(0),
            },
            &cancel,
        )
    })
    .await;
    if let Ok(Err(e)) = result {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("INFO: Chat: could not make room for the LLM before answering ({e}); answering anyway"),
        );
    }
}

/// What the model will take on the card, from its size in Ollama's list plus its context;
/// None when it is already loaded or the server cannot say.
async fn model_size(config: &LlmConfig, model: &str) -> Option<u64> {
    let client = client().ok()?;
    let base = base(config);
    if let Some(found) = loaded(&client, config).await {
        if found.models.iter().any(|(m, _)| m == model) {
            return None;
        }
    }
    let tags: Value = with_key(client.get(format!("{base}/api/tags")), config)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let size = tags["models"]
        .as_array()?
        .iter()
        .find(|m| m["name"].as_str() == Some(model) || m["model"].as_str() == Some(model))?["size"]
        .as_u64()?;
    // Measured 7 Nov 2026 on a 5080: a 6.1 GB 8B took 9.5 GB loaded with Ollama's context.
    Some(size + size / 2 + (512 << 20))
}

/// Serialises the tests that read or write the shared `UNLOADED` static, here and in `jobs`.
#[cfg(test)]
pub(crate) static UNLOADED_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Test-only: what an unload before the render would have remembered.
#[cfg(test)]
pub(crate) fn remember_unloaded(model: Option<&str>) {
    *UNLOADED.lock().unwrap_or_else(|e| e.into_inner()) = model.map(str::to_owned);
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::UNLOADED_TEST_LOCK as UNLOADED_LOCK;

    #[test]
    fn reads_what_each_server_holds_and_ignores_ram_only_models() {
        let ollama = json!({"models":[{"name":"qwen3-vl:8b-instruct","size_vram":7_000_000_000u64},{"name":"cpu-only","size_vram":0}]});
        let l = parse_loaded(Kind::Ollama, &ollama).unwrap();
        assert_eq!(
            l.models,
            vec![("qwen3-vl:8b-instruct".into(), Some(7_000_000_000))]
        );
        assert_eq!(l.size(), 7_000_000_000);
        let swap = json!({"running":[{"model":"hf.co/x:Q4_K_P","state":"ready"}]});
        let l = parse_loaded(Kind::LlamaSwap, &swap).unwrap();
        assert_eq!(l.size(), UNKNOWN_SIZE);
        assert!(parse_loaded(Kind::LlamaSwap, &json!({"data":[]})).is_none());
        assert_eq!(
            base(&LlmConfig {
                provider: Provider::Openai,
                base_url: "http://127.0.0.1:8099/v1/".into(),
                api_key: String::new()
            }),
            "http://127.0.0.1:8099"
        );
    }

    async fn server(running: Value) -> (String, tokio::sync::mpsc::Receiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = tx.send(head.clone()).await;
                let body = if head.starts_with("GET /running") || head.starts_with("GET /queue") {
                    running.to_string()
                } else {
                    "{}".into()
                };
                let status = if head.starts_with("GET /api/ps") {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        (url, rx)
    }

    /// A Basalt-style server: `/v1/models` with status entries, `POST /unload`, and 404
    /// for everything else (so the LlamaSwap and Ollama probes fail).
    async fn basalt_server(models: Value) -> (String, tokio::sync::mpsc::Receiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = tx.send(head.clone()).await;
                let (status, body) = if head.starts_with("GET /v1/models") {
                    ("200 OK", models.to_string())
                } else if head.starts_with("POST /unload") {
                    ("200 OK", "{}".into())
                } else {
                    ("404 Not Found", "{}".into())
                };
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        (url, rx)
    }

    /// A Basalt-style server whose `/v1/models` answers from a script: each call consumes
    /// one body. The heads ride a channel so the test can assert the wire the gate sent.
    async fn basalt_script_server(
        bodies: Vec<Value>,
    ) -> (String, tokio::sync::mpsc::Receiver<String>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let bodies = Arc::new(std::sync::Mutex::new(bodies));
        let calls = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = tx.send(head.clone()).await;
                let (status, body) = if head.starts_with("GET /v1/models") {
                    // One scripted body per reading; the last one repeats once the script
                    // runs out, so a settle loop never starves on the wire.
                    let call = calls.fetch_add(1, Ordering::SeqCst);
                    let body = {
                        let bodies = bodies.lock().unwrap_or_else(|e| e.into_inner());
                        if call < bodies.len() {
                            bodies[call].clone()
                        } else {
                            bodies.last().cloned().unwrap_or_default()
                        }
                    };
                    ("200 OK", body.to_string())
                } else if head.starts_with("POST /unload") {
                    ("200 OK", "{}".into())
                } else {
                    ("404 Not Found", "{}".into())
                };
                let _ = s
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            }
        });
        (url, rx)
    }

    /// A Basalt-style server for the reload leg: `/v1/models` reports the model unloaded
    /// until `POST /load` lands, then loaded; everything else 404s.
    async fn basalt_reload_server() -> (String, tokio::sync::mpsc::Receiver<String>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let loaded = Arc::new(AtomicBool::new(false));
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = tx.send(head.clone()).await;
                let (status, body) = if head.starts_with("GET /v1/models") {
                    let value = if loaded.load(Ordering::SeqCst) {
                        "loaded"
                    } else {
                        "unloaded"
                    };
                    (
                        "200 OK",
                        json!({"data":[{"id":"m1","status":{"value":value}}]}).to_string(),
                    )
                } else if head.starts_with("POST /load") {
                    loaded.store(true, Ordering::SeqCst);
                    ("200 OK", "{}".into())
                } else {
                    ("404 Not Found", "{}".into())
                };
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        (url, rx)
    }

    #[tokio::test]
    async fn basalt_style_servers_report_loaded_models_and_unload_whole() {
        let _guard = UNLOADED_LOCK.lock().await;
        let models = json!({"data":[
            {"id":"m1","status":{"value":"loaded"}},
            {"id":"m2","status":{"value":"unloaded"}}
        ]});
        // On this card: 8 GB used, 5 GB of it frees after the unload.
        let (url, mut rx) = basalt_server(models).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let mut readings = vec![8u64 << 30, 3 << 30].into_iter();
        let freed = free_llm_with(&config, Duration::from_secs(2), || {
            let v = readings.next().or(Some(3 << 30));
            async move { v }
        })
        .await;
        assert_eq!(freed.unloaded, vec!["m1".to_string()]);
        assert!(freed.skipped.is_none());
        assert_eq!(freed.freed_bytes, 5 << 30);
        assert_eq!(take_unloaded().as_deref(), Some("m1"));
        let mut heads = vec![];
        while let Ok(h) = rx.try_recv() {
            heads.push(h);
        }
        assert!(
            heads.iter().any(|h| h.starts_with("POST /unload")),
            "{heads:?}"
        );
    }

    #[tokio::test]
    async fn a_server_without_status_entries_still_skips_honestly() {
        let (url, _rx) = basalt_server(json!({"data":[{"id":"m1"}]})).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let freed = free_llm_with(&config, Duration::from_millis(300), || async {
            Some(9u64 << 30)
        })
        .await;
        assert_eq!(
            freed.skipped.as_deref(),
            Some("server cannot report loaded models")
        );
        assert!(freed.unloaded.is_empty());
    }

    #[tokio::test]
    async fn reload_llm_posts_load_and_waits_for_the_model_to_come_back() {
        let _guard = UNLOADED_LOCK.lock().await;
        // The model the unload leg would have remembered.
        *UNLOADED.lock().unwrap_or_else(|e| e.into_inner()) = Some("m1".into());
        let (url, mut rx) = basalt_reload_server().await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        // Port 9 answers nothing: no ComfyUI queue in the way.
        let idle = reqwest::Url::parse("http://127.0.0.1:9/").unwrap();
        assert!(reload_llm(&config, &idle).await);
        let mut heads = vec![];
        while let Ok(h) = rx.try_recv() {
            heads.push(h);
        }
        assert!(
            heads.iter().any(|h| h.starts_with("POST /load")),
            "{heads:?}"
        );
    }

    #[tokio::test]
    async fn reload_waits_for_the_last_render_and_never_loads_what_it_did_not_unload() {
        let _guard = UNLOADED_LOCK.lock().await;
        let (url, mut rx) = basalt_reload_server().await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let loads = |rx: &mut tokio::sync::mpsc::Receiver<String>| {
            let mut n = 0;
            while let Ok(head) = rx.try_recv() {
                n += usize::from(head.starts_with("POST /load"));
            }
            n
        };
        // Nothing was unloaded by DEAS: the idle server is left alone.
        remember_unloaded(None);
        let idle = reqwest::Url::parse("http://127.0.0.1:9/").unwrap();
        assert!(!reload_llm(&config, &idle).await);
        assert_eq!(loads(&mut rx), 0);
        // Another render waits: no load, and the model stays remembered for its end.
        remember_unloaded(Some("m1"));
        let (comfy, _queue) = server(json!({"queue_running":[],"queue_pending":[["next"]]})).await;
        let busy = reqwest::Url::parse(&comfy).unwrap();
        assert!(!reload_llm(&config, &busy).await);
        assert_eq!(loads(&mut rx), 0);
        assert!(reload_llm(&config, &idle).await);
        assert_eq!(loads(&mut rx), 1);
        assert_eq!(take_unloaded(), None);
    }

    #[tokio::test]
    async fn a_server_reporting_only_unloaded_entries_skips_honestly() {
        let (url, _rx) =
            basalt_server(json!({"data":[{"id":"m1","status":{"value":"unloaded"}}]})).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let freed = free_llm_with(&config, Duration::from_millis(300), || async {
            Some(9u64 << 30)
        })
        .await;
        assert_eq!(freed.skipped.as_deref(), Some("no model loaded"));
        assert!(freed.unloaded.is_empty());
    }

    #[tokio::test]
    async fn the_gate_settles_through_the_loading_transient_instead_of_skipping() {
        let _guard = UNLOADED_LOCK.lock().await;
        // The engine boots: the first reading says `loading` (an empty `models` list the
        // old gate would have skipped as "no model loaded"), the second says `loaded`.
        // The gate must wait and unload, never skip.
        let (url, mut rx) = basalt_script_server(vec![
            json!({"data":[{"id":"m1","status":{"value":"loading"}}]}),
            json!({"data":[{"id":"m1","status":{"value":"loaded"}}]}),
        ])
        .await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        // On this card: 8 GB used, 5 GB of it frees after the unload.
        let mut readings = vec![8u64 << 30, 3 << 30].into_iter();
        let freed = free_llm_with(&config, Duration::from_secs(2), || {
            let v = readings.next().or(Some(3 << 30));
            async move { v }
        })
        .await;
        assert_eq!(freed.unloaded, vec!["m1".to_string()]);
        assert!(freed.skipped.is_none());
        assert_eq!(freed.freed_bytes, 5 << 30);
        let mut heads = vec![];
        while let Ok(h) = rx.try_recv() {
            heads.push(h);
        }
        assert!(
            heads.iter().any(|h| h.starts_with("POST /unload")),
            "{heads:?}"
        );
    }

    #[tokio::test]
    async fn unloads_only_a_model_that_is_on_this_card_and_remembers_remote_servers() {
        let _guard = UNLOADED_LOCK.lock().await;
        let running = json!({"running":[{"model":"m","state":"ready"}]});
        // On this card: 8 GB used, 5 GB of it frees after the unload.
        let (url, mut rx) = server(running.clone()).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let mut readings = vec![8u64 << 30, 3 << 30].into_iter();
        let freed = free_llm_with(&config, Duration::from_secs(2), || {
            let v = readings.next().or(Some(3 << 30));
            async move { v }
        })
        .await;
        assert_eq!(freed.unloaded, vec!["m".to_string()]);
        assert!(freed.skipped.is_none());
        assert_eq!(freed.freed_bytes, 5 << 30);
        assert!(take_reloading());
        assert!(!take_reloading());
        let mut heads = vec![];
        while let Ok(h) = rx.try_recv() {
            heads.push(h);
        }
        assert!(
            heads
                .iter()
                .any(|h| h.starts_with("POST /api/models/unload/m")),
            "{heads:?}"
        );

        // The card here holds less than the model: never asked to unload.
        let (url, mut rx) = server(running.clone()).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let freed = free_llm_with(&config, Duration::from_millis(900), || async {
            Some(1u64 << 30)
        })
        .await;
        assert_eq!(
            freed.skipped.as_deref(),
            Some("loaded model is not on this PC's GPU")
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        while let Ok(h) = rx.try_recv() {
            assert!(!h.starts_with("POST"), "{h}");
        }

        // Unloaded, but nothing came free here (a tunnel to another box): remembered, left alone.
        let (url, mut rx) = server(running).await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        let freed = free_llm_with(&config, Duration::from_millis(900), || async {
            Some(9u64 << 30)
        })
        .await;
        assert_eq!(
            freed.skipped.as_deref(),
            Some("LLM server runs on another machine")
        );
        while rx.try_recv().is_ok() {}
        let again = free_llm_with(&config, Duration::from_millis(900), || async {
            Some(9u64 << 30)
        })
        .await;
        assert_eq!(
            again.skipped.as_deref(),
            Some("LLM server runs on another machine")
        );
        assert!(again.unloaded.is_empty());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(rx.try_recv().is_err());
    }

    /// A Basalt-style server whose `/v1/models` answers the first `ok` readings from
    /// `bodies` (the last body repeats once the script runs out), then 500s forever.
    /// The gate must not hang when the probe keeps failing after the transient starts.
    async fn basalt_flaky_server(
        ok: usize,
        bodies: Vec<Value>,
    ) -> (String, tokio::sync::mpsc::Receiver<String>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let bodies = Arc::new(std::sync::Mutex::new(bodies));
        let calls = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let _ = tx.send(head.clone()).await;
                let (status, body) = if head.starts_with("GET /v1/models") {
                    let call = calls.fetch_add(1, Ordering::SeqCst);
                    if call < ok {
                        let body = {
                            let bodies = bodies.lock().unwrap_or_else(|e| e.into_inner());
                            if call < bodies.len() {
                                bodies[call].clone()
                            } else {
                                bodies.last().cloned().unwrap_or_default()
                            }
                        };
                        ("200 OK", body.to_string())
                    } else {
                        // The transient's probe keeps failing: the gate must still exit.
                        ("500 Server Error", "{}".into())
                    }
                } else if head.starts_with("POST /unload") {
                    ("200 OK", "{}".into())
                } else {
                    ("404 Not Found", "{}".into())
                };
                let _ = s
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            }
        });
        (url, rx)
    }

    #[tokio::test]
    async fn the_gate_settle_loop_exits_on_the_deadline_even_when_the_probe_keeps_failing() {
        let _guard = UNLOADED_LOCK.lock().await;
        // A server that answers `loading` once, then 500s forever: every probe after the
        // first reads None, so the settle loop's `continue` must NOT skip the deadline
        // check. Without the independent deadline check the loop spins forever and the
        // gate hangs; the timeout below turns that hang into a failure.
        let (url, mut rx) = basalt_flaky_server(
            1,
            vec![json!({"data":[{"id":"m1","status":{"value":"loading"}}]})],
        )
        .await;
        let config = LlmConfig {
            provider: Provider::Openai,
            base_url: url,
            api_key: String::new(),
        };
        // The settle budget is 1 s; the gate must return well inside this bound.
        let freed = tokio::time::timeout(
            Duration::from_secs(5),
            free_llm_with(&config, Duration::from_secs(1), || async {
                Some(9u64 << 30)
            }),
        )
        .await
        .expect("the settle loop must exit on the deadline, not hang on the failing probe");
        // Nothing was ever loaded, so nothing was unloaded; the gate said so honestly.
        assert!(freed.unloaded.is_empty());
        assert!(freed.skipped.is_some());
        let mut heads = vec![];
        while let Ok(h) = rx.try_recv() {
            heads.push(h);
        }
        assert!(
            heads.iter().any(|h| h.starts_with("GET /v1/models")),
            "the gate probed the server: {heads:?}"
        );
    }
}
