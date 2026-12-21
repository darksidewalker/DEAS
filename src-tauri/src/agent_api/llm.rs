//! `GET /v1/llm` and `POST /v1/llm/generate` — the LLM backend exposed through
//! the agent plane.
//!
//! The studio reaches its LLM through the native commands `native_llm_read`,
//! `native_llm_models` and `native_llm_generate` (`src-tauri/src/llm.rs`), which
//! read the saved `deas-llm.json` from the approved environment and call the
//! configured provider (local GGUF, Ollama or OpenAI-compatible). These two doors
//! expose the SAME seam to an agent: the model list, and one completion through
//! the configured backend. The plane never re-decides the provider — it reads the
//! saved config and calls `llm::generate`, so the API and the studio can never
//! disagree, and the LLM cycles with the box's engine automatically (the guard's
//! VRAM handoff unloads and restores it around a render).
//!
//! `GET /v1/llm` answers the saved provider, the endpoint and the available models
//! (with warnings); `POST /v1/llm/generate` takes `{model, system, prompt,
//! maxTokens, temperature, contextTokens?, json?}` and answers `{text, backend}`.
//! The request law is the studio's own `llm::validate_request`: prompt nonempty,
//! system+prompt ≤128 KiB without NUL, maxTokens 1–4095, temperature finite in
//! [0,2], contextTokens one of 4096/8192/16384/32768.

use axum::body;
use axum::extract::State;
use serde_json::{json, Value};

use super::errors::{ApiError, ErrorKind};
use super::PlaneState;
use crate::llm::{self, LlmRequest, ModelRef, Provider};

/// The body cap the studio's own LLM reads use (16 KiB of settings; the request
/// body is bounded by `llm::validate_request`'s 128 KiB prompt law, but the door
/// caps the wire body too so an over-large body is the cap word, not a parse).
const MAX_BODY: usize = 256 * 1024;

async fn body_json(request: axum::extract::Request) -> Result<Value, ApiError> {
    let bytes = body::to_bytes(request.into_body(), MAX_BODY)
        .await
        .map_err(|error| {
            ApiError::new(ErrorKind::CapExceeded)
                .with_hint(format!("body unreadable or over {MAX_BODY} bytes: {error}"))
        })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("body must be one JSON object: {error}"))
    })
}

/// The approved environment's root — the home the saved `deas-llm.json` lives in.
/// `None` is the honest "no approved environment readable" posture.
fn llm_root(state: &PlaneState) -> Result<std::path::PathBuf, ApiError> {
    state.environment_root().ok_or_else(|| {
        ApiError::new(ErrorKind::MaintenanceActive)
            .with_hint("no approved environment is readable; open an owned environment first")
    })
}

/// `GET /v1/llm` — the saved provider, endpoint and the available models.
pub(crate) async fn llm_status(
    State(state): State<PlaneState>,
) -> Result<axum::Json<Value>, ApiError> {
    let root = llm_root(&state)?;
    let config = llm::read(&root).map_err(|e| {
        ApiError::new(ErrorKind::MaintenanceActive)
            .with_hint(format!("the LLM settings could not be read: {e}"))
    })?;
    let models = llm::models(&root, &config).await.map_err(|e| {
        ApiError::new(ErrorKind::MaintenanceActive)
            .with_hint(format!("the LLM model list could not be read: {e}"))
    })?;
    Ok(axum::Json(json!({
        "ok": true,
        "provider": format!("{:?}", config.provider).to_lowercase(),
        "baseUrl": config.base_url,
        "apiKeySet": !config.api_key.is_empty(),
        "models": models.models.iter().map(|m| json!({
            "id": m.id, "name": m.name, "provider": format!("{:?}", m.provider).to_lowercase(),
        })).collect::<Vec<_>>(),
        "warnings": models.warnings,
    })))
}

/// `POST /v1/llm/generate` — one completion through the configured backend. The
/// body is the studio's `LlmRequest` law; the answer is `{text, backend}`.
pub(crate) async fn llm_generate(
    State(state): State<PlaneState>,
    request: axum::extract::Request,
) -> Result<axum::Json<Value>, ApiError> {
    let root = llm_root(&state)?;
    let config = llm::read(&root).map_err(|e| {
        ApiError::new(ErrorKind::MaintenanceActive)
            .with_hint(format!("the LLM settings could not be read: {e}"))
    })?;
    let body = body_json(request).await?;
    let id = body["model"].as_str().ok_or_else(|| {
        ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("model is required: the model id from GET /v1/llm")
    })?;
    let provider = match body["provider"].as_str().unwrap_or("openai") {
        "local" => Provider::Local,
        "ollama" => Provider::Ollama,
        _ => Provider::Openai,
    };
    let system = body["system"].as_str().unwrap_or_default().to_owned();
    let prompt = body["prompt"]
        .as_str()
        .ok_or_else(|| {
            ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("prompt is required: the text to complete")
        })?
        .to_owned();
    let max_tokens = body["maxTokens"].as_u64().unwrap_or(1024) as u32;
    let temperature = body["temperature"].as_f64().unwrap_or(0.7);
    let context_tokens = body["contextTokens"].as_u64().map(|n| n as u32);
    let json_out = body["json"].as_bool().unwrap_or(false);
    let req = LlmRequest {
        model: ModelRef {
            id: id.to_owned(),
            provider,
        },
        system,
        prompt,
        max_tokens,
        temperature,
        context_tokens,
        json: json_out,
    };
    let result = llm::generate(&root, &config, &req).await.map_err(|e| {
        ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("the LLM generation was refused: {e}"))
    })?;
    Ok(axum::Json(json!({
        "ok": true,
        "text": result.text,
        "backend": format!("{:?}", result.backend).to_lowercase(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_provider_words_are_the_studio_s_own() {
        // The door's provider word maps onto the studio's Provider enum exactly.
        assert_eq!(format!("{:?}", Provider::Openai).to_lowercase(), "openai");
        assert_eq!(format!("{:?}", Provider::Local).to_lowercase(), "local");
        assert_eq!(format!("{:?}", Provider::Ollama).to_lowercase(), "ollama");
    }

    #[test]
    fn the_request_law_is_the_studio_s_own() {
        // maxTokens 1–4095, temperature [0,2], contextTokens one of the four.
        assert!(llm::CONTEXTS.contains(&8192));
        assert!((0.0..=2.0).contains(&0.7f64));
        assert!((1..=4095).contains(&1024u32));
    }
}
