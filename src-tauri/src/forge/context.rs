//! Long chats (PromptForge's server/chat-compact.mjs). Every turn sends the whole
//! conversation, so a working session fills the model's context. `count` says how full it
//! is: the page's ring shows that count and `make_room` asks by it, so they never disagree.
//! From `ASK_AT` the person chooses to keep going, to compact the chat or to continue in a
//! new one; from `FULL_AT` keeping going is no longer offered. Nothing is shortened without
//! that answer, and stored messages are never touched: a summary is a separate record.
//!
//! Token counts are estimates and high on purpose (3 bytes a token; English runs nearer 4,
//! and Chinese or Japanese nearer 3 bytes), because an undercount costs the turn.

use super::assistant::{self, Chat, ChatEvent, Message, SendRequest, WrittenPrompt};
use super::engine::{Data, ROUND_TIMEOUT};
use super::{chat, gpu_swap};
use crate::llm::{LlmConfig, Provider};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const ASK_AT: f64 = 0.7;
pub const FULL_AT: f64 = 0.95;
/// Compacting cuts so that about this share is used afterwards.
const TARGET: f64 = 0.4;
/// What a new summary is reckoned to cost.
const SUMMARY: usize = 800;
/// Folding less than this share is not worth a summary.
const MIN_FOLD: f64 = 0.1;
/// The latest messages that always stay as they were said, the new one included.
const KEEP: usize = 4;
/// Prompts carried word for word: the latest one of this many models.
const MAX_PROMPTS: usize = 4;
/// A picture of `ReferenceImages.tsx::prepare`'s size, to a vision model.
const PICTURE: usize = 2_400;
/// Five web results with their instructions; not known before the send.
const SEARCH: usize = 1_200;
/// The smallest context DEAS's own GGUF runner loads with (`llm_worker.py`).
const SMALLEST: usize = 8_192;
const INSTRUCTION: &str = include_str!("compact.md");

/// `send` returns this after `ChatEvent::Long`: the page asks instead of showing an error.
pub const ASKED: &str = "This chat is getting long.";
pub const STOPPED: &str = "Stopped. Nothing was changed.";

/// The older part of a conversation as the model sees it from now on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Compacted {
    /// Messages before this one are sent as `summary`.
    pub upto: usize,
    pub summary: String,
    /// The latest prompt per model from before the cut, word for word.
    #[serde(default)]
    pub prompts: Vec<WrittenPrompt>,
    /// The chat this one continues; its messages are not in this file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_title: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Parts {
    pub conversation: usize,
    pub pictures: usize,
    pub summary: usize,
    pub instructions: usize,
    pub work: usize,
    pub search: usize,
}

/// How full the model's context would be if this message were sent now.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// The model's context in tokens; None = the server has not said.
    pub limit: Option<u32>,
    pub used: usize,
    pub ask_at: f64,
    pub full_at: f64,
    pub parts: Parts,
    /// Whether compacting this chat, or a new chat with a summary, would make room.
    pub can_compact: bool,
    pub can_continue: bool,
}

impl Report {
    fn share(&self) -> Option<f64> {
        self.limit.map(|n| self.used as f64 / f64::from(n))
    }
}

fn tokens(text: &str) -> usize {
    text.len().div_ceil(3)
}

/// One request message: (its text, its pictures), in tokens.
fn weigh(message: &Value) -> (usize, usize) {
    let mut text = 8;
    let mut pictures = message["images"].as_array().map_or(0, Vec::len);
    match &message["content"] {
        Value::String(s) => text += tokens(s),
        Value::Array(parts) => {
            for part in parts {
                match part["text"].as_str() {
                    Some(s) => text += tokens(s),
                    None => pictures += 1,
                }
            }
        }
        _ => {}
    }
    if let Some(calls) = message["tool_calls"].as_array() {
        text += calls.iter().map(|c| tokens(&c.to_string())).sum::<usize>();
    }
    (text, pictures * PICTURE)
}

/// Whether one more tool result still fits, so a long guide cannot push the chat out.
pub fn fits(messages: &[Value], tools: &[Value], more: &str, limit: Option<u32>) -> bool {
    let Some(limit) = limit else { return true };
    let used: usize = messages
        .iter()
        .map(weigh)
        .map(|(text, pictures)| text + pictures)
        .sum::<usize>()
        + tools.iter().map(|t| tokens(&t.to_string())).sum::<usize>()
        + tokens(more);
    (used as f64) < f64::from(limit) * FULL_AT
}

/// A stored message as `history` replays it, near enough to choose where to cut.
fn stored(m: &Message) -> usize {
    16 + tokens(&m.content) + m.prompts.first().map_or(0, |p| tokens(&p.brief))
}

/// Counts what `send` would send for `chat`, whose last message is the one being sent.
fn count(data: &Data, req: &SendRequest, chat: &Chat, search_on: bool, ollama: bool) -> Report {
    let bare = SendRequest {
        context: None,
        ..req.clone()
    };
    let searched = req.search && search_on;
    let system = tokens(&assistant::system_prompt(data, &bare, searched, search_on));
    let all = tokens(&assistant::system_prompt(data, req, searched, search_on));
    let tools: usize = assistant::tool_definitions(data, req)
        .iter()
        .map(|t| tokens(&t.to_string()))
        .sum();
    let (mut conversation, mut pictures) = (0, 0);
    for message in assistant::history(chat, &req.pictures, None, ollama) {
        let (t, p) = weigh(&message);
        conversation += t;
        pictures += p;
    }
    let parts = Parts {
        conversation,
        pictures,
        summary: tokens(&block(chat)),
        instructions: system + tools,
        work: all - system,
        search: if searched { SEARCH } else { 0 },
    };
    Report {
        limit: None,
        used: conversation
            + pictures
            + parts.summary
            + parts.instructions
            + parts.work
            + parts.search,
        ask_at: ASK_AT,
        full_at: FULL_AT,
        parts,
        can_compact: false,
        can_continue: false,
    }
}

impl Report {
    fn within(mut self, limit: Option<u32>, chat: &Chat, retry: bool) -> Self {
        self.limit = limit;
        let Some(limit) = limit.map(f64::from) else {
            return self;
        };
        let room = |rest: usize| (rest as f64) < limit * FULL_AT;
        let p = &self.parts;
        let fixed = p.instructions + p.work + p.search + p.pictures + SUMMARY;
        self.can_compact = cut(chat, fixed, limit).is_some_and(|at| {
            room(
                fixed
                    + carried_size(chat, at)
                    + chat.messages[at..].iter().map(stored).sum::<usize>(),
            )
        });
        let Some((last, before)) = chat.messages.split_last() else {
            return self;
        };
        let old: usize = before[start(chat).min(before.len())..]
            .iter()
            .map(stored)
            .sum();
        self.can_continue = !retry
            && old as f64 >= limit * MIN_FOLD
            && room(fixed + carried_size(chat, before.len()) + stored(last));
        self
    }
}

/// Where the messages sent as they were said begin.
pub fn start(chat: &Chat) -> usize {
    chat.compacted
        .as_ref()
        .map_or(0, |c| c.upto.min(chat.messages.len()))
}

/// The message to cut at so that about `TARGET` is used, or None when too little is old.
fn cut(chat: &Chat, fixed: usize, limit: f64) -> Option<usize> {
    let from = start(chat);
    let budget = limit * TARGET - fixed as f64;
    let mut kept = 0;
    let mut at = chat.messages.len();
    while at > from {
        let next = stored(&chat.messages[at - 1]);
        if chat.messages.len() - at >= KEEP && (kept + next) as f64 > budget {
            break;
        }
        kept += next;
        at -= 1;
    }
    // The replay opens on something the person said.
    while at < chat.messages.len() && chat.messages[at].role != "user" {
        at += 1;
    }
    let folded: usize = chat.messages[from..at].iter().map(stored).sum();
    (at < chat.messages.len() && folded as f64 >= limit * MIN_FOLD).then_some(at)
}

/// Every prompt a writer made in this chat, newest first, those of the chat it continues last.
pub fn written(chat: &Chat) -> impl Iterator<Item = &WrittenPrompt> {
    let own = chat
        .messages
        .iter()
        .rev()
        .flat_map(|m| m.prompts.iter().rev());
    // A chat compacted in place still has the messages these came from.
    let before = chat.compacted.iter().filter(|c| c.from_title.is_some());
    own.chain(before.flat_map(|c| c.prompts.iter().rev()))
}

/// The latest prompt of each model from before `upto`, oldest first.
fn carried(chat: &Chat, upto: usize) -> Vec<WrittenPrompt> {
    let own = chat.messages[..upto]
        .iter()
        .rev()
        .flat_map(|m| m.prompts.iter().rev());
    let before = chat.compacted.iter().flat_map(|c| c.prompts.iter().rev());
    let mut out: Vec<WrittenPrompt> = vec![];
    for p in own.chain(before) {
        if out.len() < MAX_PROMPTS && !out.iter().any(|o| o.target == p.target) {
            out.push(p.clone());
        }
    }
    out.reverse();
    out
}

fn carried_text(p: &WrittenPrompt) -> String {
    let negative = p
        .negative
        .as_deref()
        .map(|n| format!("\n\nNegative prompt:\n{n}"))
        .unwrap_or_default();
    format!(
        "### {}\n\nThe brief: {}\n\n{}{negative}",
        p.label, p.brief, p.prompt
    )
}

fn carried_size(chat: &Chat, upto: usize) -> usize {
    carried(chat, upto)
        .iter()
        .map(|p| tokens(&carried_text(p)))
        .sum()
}

/// What stands in the system prompt for the messages that are no longer sent.
pub fn block(chat: &Chat) -> String {
    let Some(c) = &chat.compacted else {
        return String::new();
    };
    let mut parts = vec![match &c.from_title {
        Some(title) => format!("## The conversation this one continues\n\nThis chat continues an earlier one (\"{title}\"), which got too long. This is your own summary of it; the messages after it are exactly as they were said."),
        None => "## Earlier in this conversation\n\nThe start of this conversation was summarised to make room. This is your own summary of it; the messages after it are exactly as they were said.".into(),
    }, c.summary.trim().to_string()];
    let recent = &chat.messages[start(chat)..];
    let old: Vec<String> = c
        .prompts
        .iter()
        .filter(|p| {
            !recent
                .iter()
                .any(|m| m.prompts.iter().any(|r| r.target == p.target))
        })
        .map(carried_text)
        .collect();
    if !old.is_empty() {
        parts.push("## Prompts the prompt writers made earlier, word for word\n\nThe latest one for each model. A prompt the summary says was edited after that is the newer one.".into());
        parts.extend(old);
    }
    parts.join("\n\n")
}

/// The messages to summarise, as a plain transcript.
fn transcript(messages: &[Message]) -> String {
    messages
        .iter()
        .map(|m| {
            let mut text = match m.prompts.first() {
                Some(p) => format!(
                    "[The {} prompt writer wrote a prompt{}. The brief: {}]",
                    p.label,
                    if p.render.is_some() {
                        " and it was drawn"
                    } else {
                        ""
                    },
                    p.brief
                ),
                None => m.content.trim().to_string(),
            };
            if m.pictures > 0 {
                text = format!("{text}\n[{} picture(s) attached]", m.pictures);
            }
            format!(
                "{}: {}",
                if m.role == "user" { "Person" } else { "You" },
                text.trim()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Pieces of at most `size` bytes, cut after a line where there is one.
fn pieces(mut text: &str, size: usize) -> Vec<&str> {
    let mut out = vec![];
    while text.len() > size {
        let mut at = size;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let at = text[..at].rfind('\n').map_or(at, |n| n + 1);
        out.push(&text[..at]);
        text = &text[at..];
    }
    out.push(text);
    out
}

/// The model's own summary. A conversation longer than the context goes in piece by piece,
/// each with the summary so far, so nothing is left unread.
async fn summarise(
    config: &LlmConfig,
    model: &str,
    before: &str,
    messages: &[Message],
    limit: u32,
    stop: &AtomicBool,
) -> Result<String, String> {
    const FAILED: &str = "The summary could not be written, so nothing was changed. Send again, or pick another model.";
    let answer = (limit / 5).clamp(1_024, 4_000);
    let size = (limit as usize * 3 / 2).saturating_sub(INSTRUCTION.len());
    let mut summary = before.trim().to_string();
    tokio::select! {
        biased;
        _ = chat::cancelled(stop) => return Err(STOPPED.into()),
        _ = gpu_swap::make_room_for_llm(config, model) => {}
    }
    for piece in pieces(&transcript(messages), size) {
        let text = if summary.is_empty() {
            format!("## The conversation so far\n\n{piece}")
        } else {
            format!("## Your summary of the conversation before this point\n\n{summary}\n\n## What was said after that\n\n{piece}\n\nWrite one summary of all of it.")
        };
        // Told its length, and once more with half of it: a summary cut off at its ceiling has
        // lost the latest part.
        let mut written = None;
        for words in [answer / 4, answer / 8] {
            let system = format!(
                "{INSTRUCTION}\nAt most {words} words, prompts copied in full not counted."
            );
            let reply = chat::stream_round(
                chat::Round {
                    config,
                    model,
                    messages: &[
                        json!({ "role": "system", "content": system }),
                        json!({ "role": "user", "content": text }),
                    ],
                    tools: None,
                    temperature: Some(0.3),
                    top_p: None,
                    presence_penalty: None,
                    max_tokens: Some(answer),
                    timeout: ROUND_TIMEOUT,
                },
                &mut |_| {},
                stop,
            )
            .await
            .map_err(|e| format!("{FAILED} ({e})"))?;
            if stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            if !reply.truncated && !reply.content.trim().is_empty() {
                written = Some(reply.content.trim().to_string());
                break;
            }
        }
        summary = written.ok_or(FAILED)?;
    }
    Ok(summary)
}

/// Before anything is saved: asks when the chat is long, or does what the person answered.
/// `chat` ends with the message being sent. Err(`ASKED`) = the page has been asked to ask.
pub async fn make_room(
    data: &Data,
    config: &LlmConfig,
    req: &SendRequest,
    chat: &mut Chat,
    search_on: bool,
    stop: &AtomicBool,
    emit: &mut (dyn FnMut(ChatEvent) + Send),
) -> Result<(), String> {
    if chat.messages.len() < 2 {
        return Ok(());
    }
    let ollama = config.provider == Provider::Ollama;
    let counted = count(data, req, chat, search_on, ollama);
    // The answer loads the model anyway, but only a chat that could be too long waits for its size.
    let least = known(config, &req.model).map_or(SMALLEST, |n| SMALLEST.min(n as usize));
    if (counted.used as f64) < least as f64 * ASK_AT {
        return Ok(());
    }
    let known = tokio::select! {
        biased;
        _ = chat::cancelled(stop) => return Err(STOPPED.into()),
        known = limit(config, &req.model, true) => known,
    };
    let report = counted.within(known, chat, req.retry);
    let (Some(limit), Some(share)) = (report.limit, report.share()) else {
        return Ok(());
    };
    let from = start(chat);
    let before = chat.compacted.clone().unwrap_or_default();
    match req.long_chat.as_deref() {
        Some("compact") if report.can_compact => {
            let p = &report.parts;
            let fixed = p.instructions + p.work + p.search + p.pictures + SUMMARY;
            let Some(upto) = cut(chat, fixed, f64::from(limit)) else {
                return Ok(());
            };
            emit(ChatEvent::Status {
                state: "compacting".into(),
                detail: None,
            });
            let old = &chat.messages[from..upto];
            let summary = summarise(config, &req.model, &before.summary, old, limit, stop).await?;
            chat.compacted = Some(Compacted {
                upto,
                summary,
                prompts: carried(chat, upto),
                from_title: before.from_title,
            });
        }
        Some("new") if report.can_continue => {
            emit(ChatEvent::Status {
                state: "continuing".into(),
                detail: None,
            });
            let last = chat.messages.len() - 1;
            let old = &chat.messages[from..last];
            let summary = summarise(config, &req.model, &before.summary, old, limit, stop).await?;
            let compacted = Compacted {
                upto: 0,
                summary,
                prompts: carried(chat, last),
                from_title: Some(chat.title.clone()),
            };
            let message = chat.messages.pop();
            *chat = assistant::new_chat(&req.message, req.pictures.len(), &req.model);
            chat.messages.extend(message);
            chat.compacted = Some(compacted);
        }
        choice => {
            let kept = choice == Some("keep") && share < FULL_AT;
            if share >= ASK_AT && !kept && (report.can_compact || report.can_continue) {
                emit(ChatEvent::Long { report });
                return Err(ASKED.into());
            }
        }
    }
    Ok(())
}

/// The ring: the same count for a message not sent yet. Never loads a model.
pub async fn report(
    root: &std::path::Path,
    data: &Data,
    config: &LlmConfig,
    req: &SendRequest,
) -> Result<Report, String> {
    let mut chat = match req.id.as_deref() {
        Some(id) => assistant::load(root, id)?,
        None => assistant::new_chat(&req.message, 0, &req.model),
    };
    chat.messages.push(Message {
        role: "user".into(),
        content: req.message.clone(),
        pictures: req.pictures.len(),
        prompts: vec![],
        citations: vec![],
        tools: vec![],
        at: 0,
    });
    let search_on = super::search::read(root).enabled();
    let ollama = config.provider == Provider::Ollama;
    Ok(count(data, req, &chat, search_on, ollama).within(
        limit(config, &req.model, false).await,
        &chat,
        false,
    ))
}

/// A server's refusal of a request longer than its context, in words.
pub fn explain(error: String) -> String {
    let lower = error.to_lowercase();
    let long = [
        "exceeds the available context",
        "maximum context length",
        "context_length_exceeded",
        "too long for the context the local model",
    ];
    if long.iter().any(|s| lower.contains(s)) {
        "This chat is longer than the model can hold, so it could not answer. Start a new chat, or pick a model with a larger context.".into()
    } else {
        error
    }
}

// ── the model's context size ────────────────────────────────────────────────

/// What each server said last, by address and model: a model that is not loaded right now
/// (llama-swap) still has a size once it has answered.
static KNOWN: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// The context the model runs with, in tokens. `load` = the caller is about to use the
/// model, so asking may load it; without it nothing is ever loaded.
pub async fn limit(config: &LlmConfig, model: &str, load: bool) -> Option<u32> {
    if chat::is_local(model) {
        return chat::local_context(model, load).await;
    }
    let found = match config.provider {
        Provider::Local => None,
        Provider::Ollama => ollama_context(config, model).await,
        Provider::Openai | Provider::OpenaiApi => server_context(config, model, load).await,
    };
    if let Some(n) = found {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        known
            .get_or_insert_with(HashMap::new)
            .insert(key(config, model), n);
    }
    found.or_else(|| known(config, model))
}

fn key(config: &LlmConfig, model: &str) -> String {
    format!("{} {model}", gpu_swap::base(config))
}

/// The size `limit` found last; asks nobody.
pub fn known(config: &LlmConfig, model: &str) -> Option<u32> {
    if let Some(name) = model.strip_prefix("local:") {
        return crate::llm::local_context(name);
    }
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.as_ref()?.get(&key(config, model)).copied()
}

fn size(v: &Value) -> Option<u32> {
    v.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

async fn get(config: &LlmConfig, path: &str, wait: Duration) -> Option<Value> {
    let url = format!("{}{path}", gpu_swap::base(config));
    let request = gpu_swap::with_key(gpu_swap::client().ok()?.get(url), config).timeout(wait);
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

/// Ollama runs with the context DEAS asks for, or the model's own when that is smaller.
async fn ollama_context(config: &LlmConfig, model: &str) -> Option<u32> {
    let url = format!("{}/api/show", gpu_swap::base(config));
    let request = gpu_swap::client()
        .ok()?
        .post(url)
        .json(&json!({ "model": model }));
    let shown: Value = request.send().await.ok()?.json().await.ok()?;
    let own = shown["model_info"]
        .as_object()?
        .iter()
        .find(|(key, _)| key.ends_with(".context_length"))
        .and_then(|(_, v)| size(v))?;
    Some(own.min(chat::OLLAMA_NUM_CTX))
}

/// An OpenAI-compatible server has no common way to say it, so each known one is asked in
/// its own: llama-swap, llama-server, vLLM and OpenRouter, LM Studio, Ollama's /v1.
async fn server_context(config: &LlmConfig, model: &str, load: bool) -> Option<u32> {
    const QUICK: Duration = Duration::from_secs(4);
    let props = |v: Value| size(&v["default_generation_settings"]["n_ctx"]);
    if let Some(running) = get(config, "/running", QUICK).await {
        if let Some(list) = running["running"].as_array() {
            let ready = |r: &Value| r["model"] == model && r["state"] == "ready";
            let wait = match (list.iter().any(ready), load) {
                (true, _) => QUICK,
                (false, true) => ROUND_TIMEOUT,
                (false, false) => return None,
            };
            let path = format!("/upstream/{}/props", gpu_swap::in_path(model));
            return get(config, &path, wait).await.and_then(props);
        }
    }
    for (path, list, name, fields) in [
        (
            "/v1/models",
            "data",
            "id",
            &["max_model_len", "context_length"][..],
        ),
        (
            "/api/v0/models",
            "data",
            "id",
            &["loaded_context_length"][..],
        ),
        ("/api/ps", "models", "name", &["context_length"][..]),
    ] {
        let Some(found) = get(config, path, QUICK).await else {
            continue;
        };
        let entry = found[list]
            .as_array()
            .and_then(|all| all.iter().find(|m| m[name] == model));
        if let Some(n) = entry.and_then(|m| fields.iter().find_map(|f| size(&m[*f]))) {
            return Some(n);
        }
    }
    get(config, "/props", QUICK).await.and_then(props)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type Seen = Arc<Mutex<Vec<(String, String)>>>;

    /// A server answering by path; `None` = 404. Every request is kept as (path, body).
    async fn server(
        answer: impl Fn(&str, &str) -> Option<String> + Send + Sync + 'static,
    ) -> (String, Seen) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Seen::default();
        let (log, answer) = (seen.clone(), Arc::new(answer));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (log, answer) = (log.clone(), answer.clone());
                tokio::spawn(async move {
                    let mut request = vec![];
                    let mut buf = [0; 8192];
                    let (path, body) = loop {
                        let n = socket.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        request.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&request).into_owned();
                        let Some((head, body)) = text.split_once("\r\n\r\n") else {
                            continue;
                        };
                        let length: usize = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|n| n.trim().parse().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            let path = head.split(' ').nth(1).unwrap_or_default();
                            break (path.to_string(), body.to_string());
                        }
                    };
                    log.lock().unwrap().push((path.clone(), body.clone()));
                    let (status, body) = match answer(&path, &body) {
                        Some(body) if body == "HANG" => {
                            tokio::time::sleep(Duration::from_secs(30)).await;
                            return;
                        }
                        Some(body) => ("200 OK", body),
                        None => ("404 Not Found", String::new()),
                    };
                    let _ = socket
                        .write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                        .await;
                });
            }
        });
        (url, seen)
    }

    fn says(text: &str) -> String {
        let part =
            json!({ "choices": [{ "delta": { "content": text }, "finish_reason": "stop" }] });
        format!("data: {part}\n\ndata: [DONE]\n\n")
    }

    /// llama-server with 10,000 tokens: summaries get "SUMMARY", chat messages "ANSWER".
    fn llama(path: &str, body: &str) -> Option<String> {
        match path {
            "/props" => {
                Some(json!({ "default_generation_settings": { "n_ctx": 10_000 } }).to_string())
            }
            "/v1/chat/completions" if body.contains("summarising a long conversation") => {
                Some(says("SUMMARY"))
            }
            "/v1/chat/completions" => Some(says("ANSWER")),
            _ => None,
        }
    }

    fn data() -> Data {
        Data {
            pack: serde_json::from_value(json!({
                "source": {}, "config": {}, "defaults": {}, "shared": { "chat": "CHAT PROMPT" },
                "models": {}
            }))
            .unwrap(),
            tags: None,
            canon: None,
        }
    }

    fn openai(url: &str) -> LlmConfig {
        LlmConfig {
            provider: Provider::Openai,
            base_url: url.into(),
            api_key: String::new(),
        }
    }

    fn request(id: Option<&str>, message: &str, long_chat: Option<&str>) -> SendRequest {
        serde_json::from_value(
            json!({ "id": id, "message": message, "model": "m", "longChat": long_chat }),
        )
        .unwrap()
    }

    fn message(role: &str, content: &str) -> Message {
        serde_json::from_value(json!({ "role": role, "content": content })).unwrap()
    }

    /// A stored chat of ten turns, `each` estimated tokens a message, with one early prompt.
    fn long_chat(root: &Path, each: usize) -> String {
        let mut chat = assistant::new_chat("the first question", 0, "m");
        for i in 0..5 {
            chat.messages
                .push(message("user", &format!("Q{i} {}", "abc".repeat(each))));
            chat.messages.push(message(
                "assistant",
                &format!("A{i} {}", "abc".repeat(each)),
            ));
        }
        chat.messages[1].prompts = vec![serde_json::from_value(json!({
            "target": "anima", "label": "Anima", "prompt": "1girl, WORD FOR WORD", "brief": "a girl",
            "render": { "aspect": "2:3" }
        }))
        .unwrap()];
        assistant::save(root, &chat).unwrap();
        chat.id
    }

    fn bytes(root: &Path, id: &str) -> Vec<u8> {
        std::fs::read(root.join("chats").join(format!("{id}.json"))).unwrap()
    }

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("deas-context-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Sends, and returns the result with the count the page was asked with, if it was.
    async fn send(
        root: &Path,
        url: &str,
        req: SendRequest,
    ) -> (Result<Message, String>, Option<Report>) {
        let mut asked = None;
        let mut emit = |e: ChatEvent| {
            if let ChatEvent::Long { report } = e {
                asked = Some(report);
            }
        };
        let result = assistant::send(root, &data(), &openai(url), req, &mut emit).await;
        (result, asked)
    }

    fn chats(seen: &Seen) -> Vec<Value> {
        let seen = seen.lock().unwrap();
        seen.iter()
            .filter(|(path, _)| path == "/v1/chat/completions")
            .map(|(_, body)| serde_json::from_str(body).unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_long_chat_is_asked_about_before_anything_is_sent_or_saved() {
        let (url, seen) = server(llama).await;
        let root = root();
        let id = long_chat(&root, 700);
        let before = bytes(&root, &id);
        let ring = report(
            &root,
            &data(),
            &openai(&url),
            &request(Some(&id), "next", None),
        )
        .await
        .unwrap();
        let share = ring.share().unwrap();
        assert!((ASK_AT..FULL_AT).contains(&share), "{ring:?}");
        let (result, asked) = send(&root, &url, request(Some(&id), "next", None)).await;
        assert_eq!(result.unwrap_err(), ASKED);
        // The ring and the question are one count.
        assert_eq!(asked.as_ref(), Some(&ring));
        assert!(ring.can_compact && ring.can_continue);
        assert_eq!(bytes(&root, &id), before);
        assert!(chats(&seen).is_empty());
        // Keep going sends all of it.
        let (result, asked) = send(&root, &url, request(Some(&id), "next", Some("keep"))).await;
        assert_eq!(result.unwrap().content, "ANSWER");
        assert!(asked.is_none());
        assert!(chats(&seen)[0].to_string().contains("Q0 abc"));
        assert_eq!(assistant::load(&root, &id).unwrap().messages.len(), 12);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_full_chat_does_not_take_keep_going_for_an_answer() {
        let (url, seen) = server(llama).await;
        let root = root();
        let id = long_chat(&root, 960);
        let before = bytes(&root, &id);
        let (result, asked) = send(&root, &url, request(Some(&id), "next", Some("keep"))).await;
        assert_eq!(result.unwrap_err(), ASKED);
        assert!(asked.unwrap().share().unwrap() >= FULL_AT);
        assert_eq!(bytes(&root, &id), before);
        assert!(chats(&seen).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn compacting_keeps_every_message_and_sends_the_summary_with_the_latest() {
        let (url, seen) = server(llama).await;
        let root = root();
        let id = long_chat(&root, 700);
        let (result, _) = send(&root, &url, request(Some(&id), "next", Some("compact"))).await;
        assert_eq!(result.unwrap().content, "ANSWER");
        let chat = assistant::load(&root, &id).unwrap();
        assert_eq!(chat.messages.len(), 12);
        let c = chat.compacted.clone().unwrap();
        assert_eq!((c.summary.as_str(), c.prompts.len()), ("SUMMARY", 1));
        assert_eq!(chat.messages[c.upto].role, "user");
        let sent = chats(&seen);
        // Longer than one request holds: two pieces, the second with the summary so far.
        let [first, second, answer] = &sent[..] else {
            panic!("{} requests", sent.len())
        };
        assert!(first.to_string().contains("Q0 abc"));
        assert!(second.to_string().contains("SUMMARY"));
        assert!(!first.to_string().contains("WORD FOR WORD"));
        let system = answer["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("SUMMARY") && system.contains("1girl, WORD FOR WORD"));
        assert!(!answer.to_string().contains("Q0 abc") && answer.to_string().contains("Q4 abc"));
        // There is room again, and the next turn is not asked about.
        let ring = report(
            &root,
            &data(),
            &openai(&url),
            &request(Some(&id), "more", None),
        )
        .await
        .unwrap();
        assert!(
            ring.share().unwrap() < 0.5 && ring.parts.summary > 0,
            "{ring:?}"
        );
        assert!(send(&root, &url, request(Some(&id), "more", None))
            .await
            .0
            .is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_new_chat_starts_from_the_summary_and_leaves_the_old_file_alone() {
        let (url, _) = server(llama).await;
        let root = root();
        let id = long_chat(&root, 960);
        let before = bytes(&root, &id);
        let (result, _) = send(&root, &url, request(Some(&id), "go on here", Some("new"))).await;
        assert_eq!(result.unwrap().content, "ANSWER");
        assert_eq!(bytes(&root, &id), before);
        let new = assistant::list(&root)
            .into_iter()
            .find(|c| c.id != id)
            .unwrap();
        let chat = assistant::load(&root, &new.id).unwrap();
        assert_eq!(
            (chat.title.as_str(), chat.messages.len()),
            ("go on here", 2)
        );
        let c = chat.compacted.as_ref().unwrap();
        assert_eq!(
            (c.upto, c.from_title.as_deref()),
            (0, Some("the first question"))
        );
        // "Render that again" and "keep that size" still find the old chat's prompt.
        assert_eq!(
            written(&chat).next().unwrap().prompt,
            "1girl, WORD FOR WORD"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn a_summary_that_fails_or_is_stopped_changes_nothing() {
        for (reply, want) in [
            (says(""), "The summary could not be written"),
            ("HANG".into(), STOPPED),
        ] {
            let (url, seen) = server(move |path, body| {
                if path != "/v1/chat/completions" {
                    llama(path, body)
                } else {
                    Some(reply.clone())
                }
            })
            .await;
            for choice in ["compact", "new"] {
                let root = root();
                let id = long_chat(&root, 700);
                let before = bytes(&root, &id);
                seen.lock().unwrap().clear();
                let work = send(&root, &url, request(Some(&id), "next", Some(choice)));
                let stop = async {
                    while want == STOPPED && chats(&seen).is_empty() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    if want == STOPPED {
                        assert!(assistant::native_chat_cancel(id.clone()));
                    }
                };
                let ((result, _), ()) = tokio::join!(work, stop);
                assert!(result.unwrap_err().starts_with(want));
                assert_eq!(bytes(&root, &id), before);
                assert_eq!(assistant::list(&root).len(), 1);
                assert!(!assistant::native_chat_cancel(id));
                std::fs::remove_dir_all(root).unwrap();
            }
        }
    }

    #[tokio::test]
    async fn a_summary_that_runs_too_long_is_asked_for_once_more_and_shorter() {
        let tries = Arc::new(Mutex::new(vec![]));
        let log = tries.clone();
        let (url, _) = server(move |path, body| {
            if path != "/v1/chat/completions" || !body.contains("summarising a long conversation") {
                return llama(path, body);
            }
            let words = body
                .split("At most ")
                .nth(1)?
                .split(' ')
                .next()?
                .to_string();
            let mut log = log.lock().unwrap();
            log.push(words.parse::<u32>().unwrap());
            Some(if log.len() == 1 {
                says("CUT OF").replace("\"stop\"", "\"length\"")
            } else {
                says("SHORT")
            })
        })
        .await;
        let root = root();
        let id = long_chat(&root, 700);
        let (result, _) = send(&root, &url, request(Some(&id), "next", Some("compact"))).await;
        assert!(result.is_ok());
        let chat = assistant::load(&root, &id).unwrap();
        assert_eq!(chat.compacted.unwrap().summary, "SHORT");
        let tries = tries.lock().unwrap();
        assert!(tries.len() >= 2 && tries[1] == tries[0] / 2, "{tries:?}");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Under the size every model is taken to have, the ring's own answer decides.
    #[tokio::test]
    async fn a_small_context_is_asked_about_as_the_ring_shows_it() {
        let (url, seen) = server(|path, body| match path {
            "/props" => {
                Some(json!({ "default_generation_settings": { "n_ctx": 4_096 } }).to_string())
            }
            _ => llama(path, body),
        })
        .await;
        let root = root();
        let id = long_chat(&root, 220);
        let ring = report(
            &root,
            &data(),
            &openai(&url),
            &request(Some(&id), "next", None),
        )
        .await
        .unwrap();
        assert!(ring.share().unwrap() >= ASK_AT, "{ring:?}");
        assert!((ring.used as f64) < SMALLEST as f64 * ASK_AT, "{ring:?}");
        assert!(ring.can_compact || ring.can_continue, "{ring:?}");
        let (result, asked) = send(&root, &url, request(Some(&id), "next", None)).await;
        assert_eq!(result.unwrap_err(), ASKED);
        assert_eq!(asked, Some(ring));
        assert!(chats(&seen).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn an_unknown_size_is_said_and_never_asked_about() {
        let (url, _) = server(|path, body| {
            if path == "/props" {
                None
            } else {
                llama(path, body)
            }
        })
        .await;
        let root = root();
        let id = long_chat(&root, 3_000);
        let ring = report(
            &root,
            &data(),
            &openai(&url),
            &request(Some(&id), "x", None),
        )
        .await
        .unwrap();
        assert_eq!(
            (ring.limit, ring.can_compact, ring.can_continue),
            (None, false, false)
        );
        assert!(ring.used > 30_000);
        assert!(send(&root, &url, request(Some(&id), "x", None))
            .await
            .0
            .is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn each_server_is_asked_for_its_context_in_its_own_way() {
        let cases: [(&str, &str, Option<u32>); 5] = [
            (
                "/v1/models",
                r#"{"data":[{"id":"x","max_model_len":1},{"id":"m","max_model_len":40960}]}"#,
                Some(40_960),
            ),
            (
                "/v1/models",
                r#"{"data":[{"id":"m","context_length":131072}]}"#,
                Some(131_072),
            ),
            (
                "/api/v0/models",
                r#"{"data":[{"id":"m","loaded_context_length":4096,"max_context_length":32768}]}"#,
                Some(4_096),
            ),
            (
                "/api/ps",
                r#"{"models":[{"name":"m","context_length":16384}]}"#,
                Some(16_384),
            ),
            (
                "/v1/models",
                r#"{"data":[{"id":"m","meta":{"n_ctx_train":262144}}]}"#,
                None,
            ),
        ];
        for (path, body, want) in cases {
            let (url, _) = server(move |p, _| (p == path).then(|| body.to_string())).await;
            assert_eq!(limit(&openai(&url), "m", false).await, want, "{path}");
        }
        // Ollama runs with what DEAS asks for, or the model's own when that is smaller.
        for (own, want) in [(262_144, 32_768), (8_192, 8_192)] {
            let (url, _) = server(move |p, _| {
                (p == "/api/show")
                    .then(|| json!({ "model_info": { "qwen3vl.context_length": own } }).to_string())
            })
            .await;
            let config = LlmConfig {
                provider: Provider::Ollama,
                ..openai(&url)
            };
            assert_eq!(limit(&config, "m", false).await, Some(want));
        }
    }

    #[tokio::test]
    async fn the_ring_never_makes_llama_swap_load_a_model() {
        let running = Arc::new(AtomicBool::new(false));
        let state = running.clone();
        let (url, seen) = server(move |path, _| match path {
            "/running" if state.load(Ordering::Relaxed) => {
                Some(r#"{"running":[{"model":"org/m:Q4","state":"ready"}]}"#.into())
            }
            "/running" => Some(r#"{"running":[]}"#.into()),
            "/upstream/org/m:Q4/props" => {
                Some(r#"{"default_generation_settings":{"n_ctx":65536}}"#.into())
            }
            _ => None,
        })
        .await;
        let config = openai(&url);
        assert_eq!(limit(&config, "org/m:Q4", false).await, None);
        assert!(!seen
            .lock()
            .unwrap()
            .iter()
            .any(|(path, _)| path.starts_with("/upstream")));
        running.store(true, Ordering::Relaxed);
        assert_eq!(limit(&config, "org/m:Q4", false).await, Some(65_536));
        // Unloaded again: the size it said last still stands.
        running.store(false, Ordering::Relaxed);
        assert_eq!(limit(&config, "org/m:Q4", false).await, Some(65_536));
    }

    #[test]
    fn counts_run_high_and_pieces_lose_nothing() {
        assert_eq!(tokens("abcdef"), 2);
        assert_eq!(tokens("界界界"), 3);
        let text = "line one\n界界界界\nthe third line is longer\n".repeat(9);
        for size in [7, 20, 1000] {
            let all = pieces(&text, size);
            assert_eq!(all.concat(), text);
            assert!(all.iter().all(|p| p.len() <= size));
        }
        let picture = chat::user_with_images("look", &["data:image/png;base64,AAAA".into()], true);
        assert_eq!(weigh(&picture), (10, PICTURE));
        assert!(!fits(
            &[json!({ "content": "x" })],
            &[],
            &"abc".repeat(1000),
            Some(1000)
        ));
        assert!(fits(
            &[json!({ "content": "x" })],
            &[],
            &"abc".repeat(1000),
            None
        ));
        let refused = explain("LLM server returned HTTP 400: request (1915 tokens) exceeds the available context size (1024 tokens)".into());
        assert!(refused.starts_with("This chat is longer than the model can hold"));
        assert_eq!(explain("other".into()), "other");
    }
}
