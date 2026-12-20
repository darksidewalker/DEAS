//! `GET /v1/wizards` — the Dark Wizards surface exposed through the agent plane.
//!
//! The Studio's Dark Wizards tab is data-driven off `src/wizards/builtin.json`
//! (the same file the UI's `src/lib/wizards.ts` reads and validates). This module
//! embeds that file once, validates each descriptor the way the UI does, and —
//! for every strategy and video method — attaches the INSTALLED models that fit,
//! in the same family-order-then-name order the UI's `wizardChoices` /
//! `wizardVideoChoices` compute. A caller therefore gets exactly the options the
//! wizard would offer, path-free by the library identity law (`library::identity_row`
//! never leaks a local path).
//!
//! The plane never runs a wizard: it exposes the descriptors and the model seats.
//! Composing the prompt (the `{target}` / `{replacement}` / `{field|fallback}`
//! placeholders) and queueing the row is the caller's job through the ordinary
//! `POST /v1/queue` door.

use std::sync::OnceLock;

use axum::extract::State;
use serde_json::{json, Value};

use super::defaults;
use super::library;
use super::resolver;
use super::PlaneState;

/// `src/wizards/builtin.json` embedded once; the single home of the wizard data.
const WIZARD_JSON: &str = include_str!("../../../src/wizards/builtin.json");

/// The model categories a wizard strategy may seat (mirrors `src/lib/wizards.ts`
/// `modelCategories`): a checkpoint, a diffusion model or a unet — never a vae,
/// lora or text encoder.
const MODEL_CATEGORIES: [&str; 3] = ["checkpoints", "diffusion_models", "unet"];

/// The parsed wizard array, validated once. An entry that fails the UI's own
/// descriptor law is dropped, never half-served (the same filter the UI applies
/// in `builtinWizards`).
fn wizard_view() -> &'static Vec<Value> {
    static VIEW: OnceLock<Vec<Value>> = OnceLock::new();
    VIEW.get_or_init(|| {
        let rows: Vec<Value> =
            serde_json::from_str(WIZARD_JSON).expect("bundled wizard data is valid JSON");
        let known = known_family_ids();
        rows.into_iter()
            .filter(|w| valid_wizard(w, &known))
            .collect()
    })
}

/// The set of family ids the family plugin declares — the same allowlist the UI's
/// `familyIds` set is built from (`src/families/builtin.json` ids).
fn known_family_ids() -> std::collections::HashSet<String> {
    defaults::builtin_view()
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("id").and_then(Value::as_str))
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A strategy id / wizard id is a lower-case word with dashes (the UI's
/// `/^[a-z][a-z0-9-]*$/`).
fn is_word(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The UI's `validStrategy` law, ported: known families, a t2i/reference or
/// i2i/edit pipeline pair, a bounded positive template, and the object / mask /
/// cfg blocks each agreeing with the fields that require them.
fn valid_strategy(s: &Value, known: &std::collections::HashSet<String>) -> bool {
    let Some(id) = s.get("id").and_then(Value::as_str) else {
        return false;
    };
    if !is_word(id) {
        return false;
    }
    let families: Vec<&str> = s
        .get("families")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if families.is_empty() || !families.iter().all(|f| known.contains(*f)) {
        return false;
    }
    let pipeline = s.get("pipeline").and_then(Value::as_str).unwrap_or("");
    let source = s.get("source").and_then(Value::as_str).unwrap_or("");
    let edit = s.get("edit").and_then(Value::as_str);
    let pipeline_ok = match source {
        "reference" => pipeline == "t2i" && edit.is_none(),
        "edit" => pipeline == "i2i" && matches!(edit, Some("inpaint") | Some("resample")),
        _ => false,
    };
    if !pipeline_ok {
        return false;
    }
    let positive = s.get("positive").and_then(Value::as_str).unwrap_or("");
    if positive.is_empty() || positive.chars().count() > 2000 {
        return false;
    }
    // objectPositive and objectFamilies ride together or not at all.
    let has_object_positive = s.get("objectPositive").is_some();
    let has_object_families = s.get("objectFamilies").is_some();
    if has_object_positive != has_object_families {
        return false;
    }
    if has_object_positive {
        let op = s
            .get("objectPositive")
            .and_then(Value::as_str)
            .unwrap_or("");
        if op.is_empty() || op.chars().count() > 2000 {
            return false;
        }
        let object_families: Vec<&str> = s
            .get("objectFamilies")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if object_families.is_empty() || !object_families.iter().all(|f| known.contains(*f)) {
            return false;
        }
        // Every object family must also be a strategy family.
        if !object_families.iter().all(|f| families.contains(f)) {
            return false;
        }
    }
    let needs_mask = s.get("needsMask").and_then(Value::as_bool);
    if needs_mask != Some(edit == Some("inpaint")) {
        return false;
    }
    if let Some(denoise) = s.get("denoise").and_then(Value::as_f64) {
        if source != "edit" || !(denoise > 0.0 && denoise <= 1.0) {
            return false;
        }
    }
    if let Some(grow) = s.get("maskGrow").and_then(Value::as_u64) {
        if needs_mask != Some(true) || grow > 512 {
            return false;
        }
    }
    if let Some(blur) = s.get("maskBlur").and_then(Value::as_u64) {
        if needs_mask != Some(true) || blur > 31 {
            return false;
        }
    }
    if let Some(cfg) = s.get("cfg").and_then(Value::as_object) {
        if cfg.is_empty() {
            return false;
        }
        for (family, value) in cfg {
            if !families.contains(&family.as_str()) {
                return false;
            }
            match value.as_f64() {
                Some(n) if n.is_finite() && n > 0.0 && n <= 30.0 => {}
                _ => return false,
            }
        }
    }
    true
}

/// The UI's `validVideoMethod` law, ported.
fn valid_video_method(m: &Value, known: &std::collections::HashSet<String>) -> bool {
    let Some(id) = m.get("id").and_then(Value::as_str) else {
        return false;
    };
    if !is_word(id) {
        return false;
    }
    let families: Vec<&str> = m
        .get("families")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if families.is_empty() || !families.iter().all(|f| known.contains(*f)) {
        return false;
    }
    let pipeline = m.get("pipeline").and_then(Value::as_str).unwrap_or("");
    if pipeline != "v2v" && pipeline != "i2v" {
        return false;
    }
    let positive = m.get("positive").and_then(Value::as_str).unwrap_or("");
    if positive.is_empty() || positive.chars().count() > 2000 {
        return false;
    }
    match pipeline {
        "v2v" => match m.get("sourceStrength").and_then(Value::as_f64) {
            Some(n) if n.is_finite() && (0.0..=1.0).contains(&n) => {}
            _ => return false,
        },
        _ => {
            if m.get("sourceStrength").is_some() {
                return false;
            }
        }
    }
    match m.get("maxSeconds").and_then(Value::as_f64) {
        Some(n) if n.is_finite() && (1.0..=30.0).contains(&n) => {}
        _ => return false,
    }
    true
}

/// The UI's `validWizard` law, ported: a word id, image media, known fields, at
/// least one valid strategy with unique ids, a library name, and valid video
/// methods with unique ids.
fn valid_wizard(w: &Value, known: &std::collections::HashSet<String>) -> bool {
    let Some(id) = w.get("id").and_then(Value::as_str) else {
        return false;
    };
    if !is_word(id) || w.get("media").and_then(Value::as_str) != Some("image") {
        return false;
    }
    let fields: Vec<&str> = w
        .get("fields")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if fields.is_empty() || !fields.iter().all(|f| *f == "target" || *f == "replacement") {
        return false;
    }
    let strategies: Vec<&Value> = w
        .get("strategies")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    if strategies.is_empty() || !strategies.iter().all(|s| valid_strategy(s, known)) {
        return false;
    }
    // Unique strategy ids.
    let mut ids: Vec<&str> = strategies
        .iter()
        .filter_map(|s| s.get("id").and_then(Value::as_str))
        .collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    if ids.len() != before {
        return false;
    }
    // The UI's objectVia law: a strategy that points at another strategy must
    // point at one that EXISTS and CARRIES an objectPositive (the object picture
    // rides that strategy's template, not its own).
    for s in &strategies {
        if let Some(via) = s.get("objectVia").and_then(Value::as_str) {
            if via == s.get("id").and_then(Value::as_str).unwrap_or("") {
                return false;
            }
            if s.get("objectPositive").is_some() {
                return false;
            }
            let target = strategies.iter().any(|o| {
                o.get("id").and_then(Value::as_str) == Some(via)
                    && o.get("objectPositive")
                        .and_then(Value::as_str)
                        .is_some_and(|p| !p.is_empty())
            });
            if !target {
                return false;
            }
        }
    }
    let library_name = w.get("library").and_then(Value::as_str).unwrap_or("");
    if library_name.trim().is_empty() {
        return false;
    }
    if let Some(video) = w.get("video").and_then(Value::as_array) {
        if video.is_empty() || !video.iter().all(|m| valid_video_method(m, known)) {
            return false;
        }
        let mut vids: Vec<&str> = video
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str))
            .collect();
        vids.sort_unstable();
        let before = vids.len();
        vids.dedup();
        if vids.len() != before {
            return false;
        }
    }
    true
}

/// The installed models that fit a set of families, in family-order-then-name
/// order (the UI's `wizardChoices` seat law). Path-free: `library::identity_row`.
fn installed_models(entries: &[resolver::LibraryEntry], families: &[&str]) -> Vec<Value> {
    let mut selected: Vec<&resolver::LibraryEntry> = entries
        .iter()
        .filter(|entry| {
            MODEL_CATEGORIES.contains(&entry.category.as_str())
                && entry
                    .family
                    .as_deref()
                    .is_some_and(|family| families.contains(&family))
        })
        .collect();
    selected.sort_by(|left, right| {
        let left_order = families
            .iter()
            .position(|f| *f == left.family.as_deref().unwrap_or(""))
            .unwrap_or(usize::MAX);
        let right_order = families
            .iter()
            .position(|f| *f == right.family.as_deref().unwrap_or(""))
            .unwrap_or(usize::MAX);
        left_order
            .cmp(&right_order)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    selected
        .iter()
        .map(|entry| library::identity_row(entry))
        .collect()
}

/// One strategy's seat list, attached as `models`.
fn strategy_with_models(strategy: &Value, entries: &[resolver::LibraryEntry]) -> Value {
    let families: Vec<&str> = strategy
        .get("families")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = strategy.clone();
    out["models"] = json!(installed_models(entries, &families));
    out
}

/// `GET /v1/wizards` — the Dark Wizards descriptors with their installed model
/// seats. Read-only, control lane, no body: the plane exposes the options, the
/// caller composes the prompt and queues the row.
pub(crate) async fn wizards_surface(
    State(state): State<PlaneState>,
) -> Result<axum::Json<Value>, super::errors::ApiError> {
    let entries = super::routes::library_entries(&state)?;
    let wizards: Vec<Value> = wizard_view()
        .iter()
        .map(|wizard| {
            let mut out = wizard.clone();
            if let Some(strategies) = out.get_mut("strategies").and_then(Value::as_array_mut) {
                for strategy in strategies.iter_mut() {
                    *strategy = strategy_with_models(strategy, &entries);
                }
            }
            if let Some(video) = out.get_mut("video").and_then(Value::as_array_mut) {
                for method in video.iter_mut() {
                    let families: Vec<&str> = method
                        .get("families")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    method["models"] = json!(installed_models(&entries, &families));
                }
            }
            out
        })
        .collect();
    Ok(axum::Json(json!({
        "ok": true,
        "count": wizards.len(),
        "wizards": wizards,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_wizard_data_parses_and_validates() {
        let view = wizard_view();
        assert!(
            !view.is_empty(),
            "the bundled wizard data must expose at least one wizard"
        );
        for wizard in view {
            assert_eq!(wizard["media"], json!("image"));
            assert!(wizard["strategies"]
                .as_array()
                .is_some_and(|a| !a.is_empty()));
        }
    }

    #[test]
    fn a_malformed_descriptor_is_dropped_not_half_served() {
        let known: std::collections::HashSet<String> = ["anima".to_owned()].into_iter().collect();
        // Unknown family.
        let bad = json!({"id":"x","media":"image","fields":["target"],
            "strategies":[{"id":"s","families":["nope"],"pipeline":"t2i","source":"reference","positive":"p","needsMask":false}],
            "library":"L"});
        assert!(!valid_wizard(&bad, &known));
        // Empty library name.
        let bad2 = json!({"id":"x","media":"image","fields":["target"],
            "strategies":[{"id":"s","families":["anima"],"pipeline":"t2i","source":"reference","positive":"p","needsMask":false}],
            "library":"  "});
        assert!(!valid_wizard(&bad2, &known));
    }

    #[test]
    fn the_object_via_rule_is_enforced() {
        let known: std::collections::HashSet<String> = ["anima".to_owned()].into_iter().collect();
        // objectVia must name a strategy that EXISTS and carries an objectPositive.
        let dangling = json!({"id":"x","media":"image","fields":["target"],
            "strategies":[
                {"id":"s","families":["anima"],"pipeline":"t2i","source":"reference","positive":"p","needsMask":false,"objectVia":"ghost"},
                {"id":"o","families":["anima"],"pipeline":"t2i","source":"reference","positive":"q","needsMask":false}],
            "library":"L"});
        assert!(
            !valid_wizard(&dangling, &known),
            "objectVia names no strategy with an objectPositive"
        );
        // A valid objectVia: the target carries objectPositive + objectFamilies.
        let ok = json!({"id":"x","media":"image","fields":["target"],
            "strategies":[
                {"id":"s","families":["anima"],"pipeline":"t2i","source":"reference","positive":"p","needsMask":false,"objectVia":"o"},
                {"id":"o","families":["anima"],"objectFamilies":["anima"],"objectPositive":"op","pipeline":"t2i","source":"reference","positive":"q","needsMask":false}],
            "library":"L"});
        assert!(
            valid_wizard(&ok, &known),
            "a strategy pointing at an object-positive sibling is legal"
        );
    }
}
