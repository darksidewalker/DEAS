//! Saved keys that travel together with other settings: the browser sees that there is one, never
//! which one (project rules §11).
use deas_headless::{AppHandle, Manager};
use serde_json::{Map, Value};
use std::path::Path;

/// Stands for "the saved key"; a valid value for both settings, so the forms accept it.
pub const SAVED: &str = "********";

fn language_model(args: &Map<String, Value>) -> Option<crate::llm::LlmConfig> {
    crate::llm::read(Path::new(args.get("root")?.as_str()?)).ok()
}
fn agent_key(app: &AppHandle) -> Option<String> {
    let folder = app.path().app_data_dir().ok()?;
    let saved = crate::agent_api::settings_bridge::settings_read(&folder).ok()?;
    Some(saved.get("standingKey")?.as_str()?.to_owned())
}
fn origin(address: &str) -> Option<String> {
    Some(
        reqwest::Url::parse(address)
            .ok()?
            .origin()
            .ascii_serialization(),
    )
}

/// Puts the saved key back where the browser sent its placeholder.
pub fn restore(command: &str, args: &mut Map<String, Value>) -> Result<(), &'static str> {
    match command {
        "native_llm_write" if args["config"]["apiKey"] == SAVED => {
            let saved = language_model(args).ok_or("savedKey")?;
            let target = args["config"]["baseUrl"].as_str().and_then(origin);
            // Otherwise a changed address would be sent the key, and that reads it.
            if target.is_none() || target != origin(&saved.base_url) {
                return Err("keyForOtherAddress");
            }
            args["config"]["apiKey"] = saved.api_key.into();
        }
        "native_agent_settings_write" if args["patch"]["standingKey"] == SAVED => {
            if let Some(patch) = args["patch"].as_object_mut() {
                // Absent keeps what is saved.
                patch.remove("standingKey");
            }
        }
        _ => {}
    }
    Ok(())
}

/// The saved keys these commands could answer with, before and after they ran.
pub fn known(app: &AppHandle, command: &str, args: &Map<String, Value>) -> Vec<String> {
    let mut known = match command {
        "native_llm_read" | "native_llm_write" => {
            vec![language_model(args).map(|saved| saved.api_key)]
        }
        "native_agent_settings_read" | "native_agent_settings_write" => vec![agent_key(app)],
        _ => return Vec::new(),
    };
    known.push(
        args.get("config")
            .and_then(|c| c["apiKey"].as_str())
            .map(Into::into),
    );
    known.push(
        args.get("patch")
            .and_then(|p| p["standingKey"].as_str())
            .map(Into::into),
    );
    known
        .into_iter()
        .flatten()
        .filter(|key| !key.is_empty() && key != SAVED)
        .collect()
}

/// Replaces the keys wherever they appear in an answer, also inside a sentence.
pub fn hide(value: &mut Value, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    match value {
        Value::String(text) => {
            for key in keys {
                if text.contains(key.as_str()) {
                    *text = text.replace(key.as_str(), SAVED);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|value| hide(value, keys)),
        Value::Object(map) => map.values_mut().for_each(|value| hide(value, keys)),
        _ => {}
    }
}
