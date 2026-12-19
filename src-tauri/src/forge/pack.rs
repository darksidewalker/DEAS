//! The Forge data pack: PromptForge's composed system prompts, segment blocks,
//! tool definitions, guidance documents and registry settings for the image
//! models, exported by PromptForge's own loaders so the text is exactly what
//! PromptForge sends. Read once per write; it is a small JSON file.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub const SEPARATOR: &str = "\n\n---\n\n";

#[derive(Debug, Deserialize)]
pub struct Pack {
    pub source: Value,
    #[serde(default)]
    pub creativity_order: Vec<String>,
    pub config: Value,
    pub defaults: Value,
    pub shared: Shared,
    pub models: HashMap<String, PackModel>,
    /// The reference roles in file order: the order pictures are numbered in.
    #[serde(skip)]
    pub role_order: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Shared {
    #[serde(default)]
    pub meta_segment: Option<String>,
    #[serde(default)]
    pub tag_search: Option<String>,
    #[serde(default)]
    pub guidance: Option<String>,
    /// PromptForge's second-pass instruction; without it there is no Second pass.
    #[serde(default)]
    pub second_pass: Option<String>,
    /// The reading pass before a write with reference pictures.
    #[serde(default)]
    pub reference_blueprint: Option<String>,
    /// Analyze's read-back of one reference picture.
    #[serde(default)]
    pub reference_analysis: Option<String>,
    /// Chat's system prompt (PromptForge's prompts/chat/default.md).
    #[serde(default)]
    pub chat: Option<String>,
    /// The video models' composed prompts, which Chat reads as guides.
    #[serde(default)]
    pub video_guides: HashMap<String, Guide>,
}

#[derive(Debug, Deserialize)]
pub struct Guide {
    pub label: String,
    pub system: String,
}

#[derive(Debug, Deserialize)]
pub struct PackModel {
    pub entry: Value,
    /// The Layout Studio's Rewrite instruction (MOSS only).
    #[serde(default)]
    pub layout_rewrite: Option<String>,
    pub system: String,
    #[serde(default)]
    pub system_by_mode: HashMap<String, String>,
    #[serde(default)]
    pub segment_blocks: HashMap<String, String>,
    #[serde(default)]
    pub guidance_tool: Vec<Value>,
    #[serde(default)]
    pub guidance_docs: HashMap<String, String>,
    #[serde(default)]
    pub search_tool: Vec<Value>,
}

impl Pack {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = super::data::read(path).map_err(|e| {
            format!(
                "Prompt Forge data pack unavailable ({}): {e}",
                path.display()
            )
        })?;
        let mut pack: Pack = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Prompt Forge data pack is invalid: {e}"))?;
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Defaults {
            image_reference_roles: Keys,
        }
        #[derive(Deserialize)]
        struct Order {
            #[serde(default)]
            defaults: Defaults,
        }
        pack.role_order = serde_json::from_slice::<Order>(&bytes)
            .map(|o| o.defaults.image_reference_roles.0)
            .unwrap_or_default();
        pack.add_deas_models(&path.with_file_name("deas-models.json"))?;
        pack.apply_h3_guide_override(&path.with_file_name("h3-guide.md"));
        Ok(pack)
    }

    /// Licence-proof H3 guide (Chat's `read_guide`), in precedence order: an
    /// `h3-guide.md` the user placed beside `forge-pack.json` (the same directory
    /// as `DEAS_FORGE_DATA` / `<environment>/forge-data`; DEAS never downloads
    /// it — the user obtains MiniMax's guide under its own licence) replaces the
    /// shipped guide; else, when the pack only carries PromptForge's reduced note,
    /// the bundled DEAS-authored generic guide takes over, so H3 needs no licensed
    /// text. MiniMax's own documents are never shipped (see the
    /// `bundled_forge_data_carries_no_minimax_guide_text` test). Missing,
    /// oversized (> 1 MiB), non-UTF-8 or blank files leave the previous guide
    /// untouched.
    fn apply_h3_guide_override(&mut self, path: &Path) {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.len() <= 1024 * 1024 {
                if let Ok(text) = String::from_utf8(bytes) {
                    if !text.trim().is_empty() {
                        if let Some(guide) = self.shared.video_guides.get_mut("h3") {
                            guide.system = text;
                        }
                        return;
                    }
                }
            }
        }
        let reduced = self
            .shared
            .video_guides
            .get("h3")
            .is_some_and(|g| g.system.starts_with("# Note on reference material"));
        if reduced {
            if let Some(bytes) = super::data::bundled("h3-generic-guide.md") {
                if let Ok(text) = std::str::from_utf8(bytes) {
                    if !text.trim().is_empty() {
                        if let Some(guide) = self.shared.video_guides.get_mut("h3") {
                            guide.system = text.to_owned();
                        }
                    }
                }
            }
        }
    }

    /// DEAS-owned writers (`deas-models.json`) for models the upstream pack lacks: each
    /// inherits its `base` model's entry and shared rules, then overrides them with its own.
    fn add_deas_models(&mut self, path: &Path) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Extra {
            base: String,
            entry: serde_json::Map<String, Value>,
            system: String,
            #[serde(default)]
            segment_blocks: HashMap<String, String>,
        }
        #[derive(Deserialize)]
        struct Extras {
            models: HashMap<String, Extra>,
        }
        let bytes = super::data::read(path)
            .map_err(|e| format!("Prompt Forge DEAS writers unavailable: {e}"))?;
        let extras: Extras = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Prompt Forge DEAS writers are invalid: {e}"))?;
        for (key, extra) in extras.models {
            if self.models.contains_key(&key) {
                continue; // Upstream gained its own writer: it wins.
            }
            // A pack without the base (test fixtures, partial overrides) simply lacks this writer.
            let Some(base) = self.models.get(&extra.base) else {
                continue;
            };
            let mut entry = base.entry.as_object().cloned().unwrap_or_default();
            entry.extend(extra.entry);
            entry.insert("base".into(), Value::String(extra.base.clone()));
            // The base system is the shared rules, the separator, then its own model file.
            let shared = base.system.split(SEPARATOR).next().unwrap_or_default();
            let model = PackModel {
                entry: Value::Object(entry),
                layout_rewrite: None,
                system: format!("{shared}{SEPARATOR}{}", extra.system),
                system_by_mode: HashMap::new(),
                segment_blocks: extra.segment_blocks,
                guidance_tool: vec![],
                guidance_docs: HashMap::new(),
                search_tool: vec![],
            };
            self.models.insert(key, model);
        }
        Ok(())
    }
}

/// Object keys in the order the pack file has them. The parsed pack's maps are
/// sorted, and PromptForge's tiles, styles and presets are shown in file order.
#[derive(Debug, Default)]
pub struct Keys(pub Vec<String>);

impl<'de> serde::Deserialize<'de> for Keys {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Keys;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object or a list of names")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Keys, A::Error> {
                let mut out = vec![];
                while let Some((k, _)) = a.next_entry::<String, serde::de::IgnoredAny>()? {
                    out.push(k);
                }
                Ok(Keys(out))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Keys, A::Error> {
                let mut out = vec![];
                while let Some(v) = a.next_element::<Value>()? {
                    if let Some(s) = v.as_str() {
                        out.push(s.to_string());
                    }
                }
                Ok(Keys(out))
            }
        }
        d.deserialize_any(V)
    }
}

impl PackModel {
    pub fn str(&self, key: &str) -> Option<&str> {
        self.entry.get(key).and_then(Value::as_str)
    }
    pub fn strings(&self, key: &str) -> Vec<String> {
        self.entry
            .get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.entry
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    /// `tag_style: space|underscore` marks the booru models.
    pub fn tag_style(&self) -> Option<&str> {
        self.str("tag_style")
    }
    pub fn modes(&self) -> Vec<String> {
        self.strings("modes")
    }
    /// The contract for this mode: `segments_by_mode`, else `segments`.
    pub fn expected(&self, mode: Option<&str>) -> Vec<String> {
        mode.and_then(|m| {
            self.entry
                .get("segments_by_mode")?
                .get(m)?
                .as_array()
                .cloned()
        })
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| self.strings("segments"))
    }
    pub fn system_for(&self, mode: Option<&str>) -> &str {
        mode.and_then(|m| self.system_by_mode.get(m))
            .map_or(self.system.as_str(), String::as_str)
    }
    /// What a person may switch off: the explaining segments and the negative.
    pub fn optional(&self) -> Vec<String> {
        let mut out = self.strings("meta_segments");
        if self.entry.get("has_negative").and_then(Value::as_bool) != Some(false) {
            out.extend(
                self.strings("segments")
                    .into_iter()
                    .filter(|l| l.to_lowercase().contains("negative")),
            );
        }
        out.dedup();
        out
    }
}

/// `prompts.segmentTail`: the contract list, the shared note before the first
/// explaining segment, then each segment's own block.
pub fn segment_tail(pack: &Pack, model: &PackModel, labels: &[String]) -> String {
    if labels.is_empty() {
        return String::new();
    }
    let list = labels
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{}. `{l}`", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let mut parts = vec![format!("## Segments to emit\n\n{list}")];
    let meta = model.strings("meta_segments");
    let mut meta_done = false;
    for label in labels {
        if meta.contains(label) && !meta_done {
            if let Some(shared) = pack
                .shared
                .meta_segment
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                parts.push(shared.to_string());
            }
            meta_done = true;
        }
        if let Some(block) = model.segment_blocks.get(label).filter(|b| !b.is_empty()) {
            parts.push(block.clone());
        }
    }
    parts.join(SEPARATOR)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_pack(dir: &Path) {
        let pack = serde_json::json!({
            "source": {"project": "PromptForge", "commit": "test"},
            "config": {}, "defaults": {},
            "shared": {"video_guides": {"h3": {"label": "MiniMax H3", "system": "REDUCED"}}},
            "models": {}
        });
        std::fs::write(
            dir.join("forge-pack.json"),
            serde_json::to_vec(&pack).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn h3_guide_override_replaces_only_with_a_supplied_file() {
        let dir = std::env::temp_dir().join(format!("deas-pack-h3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        minimal_pack(&dir);
        assert_eq!(
            Pack::load(&dir.join("forge-pack.json"))
                .unwrap()
                .shared
                .video_guides["h3"]
                .system,
            "REDUCED"
        );
        std::fs::write(dir.join("h3-guide.md"), "FULL OFFICIAL GUIDE").unwrap();
        assert_eq!(
            Pack::load(&dir.join("forge-pack.json"))
                .unwrap()
                .shared
                .video_guides["h3"]
                .system,
            "FULL OFFICIAL GUIDE"
        );
        std::fs::write(dir.join("h3-guide.md"), "  \n").unwrap();
        assert_eq!(
            Pack::load(&dir.join("forge-pack.json"))
                .unwrap()
                .shared
                .video_guides["h3"]
                .system,
            "REDUCED"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reduced_h3_note_falls_back_to_the_bundled_generic_guide() {
        let dir = std::env::temp_dir().join(format!("deas-pack-h3-generic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        minimal_pack(&dir);
        // A pack carrying only PromptForge's reduced note gets the DEAS generic guide.
        let raw = std::fs::read_to_string(dir.join("forge-pack.json")).unwrap();
        std::fs::write(
            dir.join("forge-pack.json"),
            raw.replace("REDUCED", "# Note on reference material\\n\\nreduced"),
        )
        .unwrap();
        let guide = Pack::load(&dir.join("forge-pack.json"))
            .unwrap()
            .shared
            .video_guides["h3"]
            .system
            .clone();
        assert!(
            guide.starts_with("# MiniMax H3 — DEAS generic guide"),
            "{guide}"
        );
        assert!(guide.contains("integrated_multimodal_description"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A directory that does not exist: every forge-data name falls back to the bundle.
    fn bundle_only() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "deas-pack-bundle-only-{}-missing",
            std::process::id()
        ))
    }

    #[test]
    fn bundled_pack_serves_the_deas_generic_h3_guide() {
        // Fails when a PromptForge re-export changes the reduced note's header: then
        // decide again what Chat's H3 guide is, instead of silently serving the note.
        let dir = bundle_only();
        assert!(!dir.exists());
        let pack = Pack::load(&dir.join("forge-pack.json")).unwrap();
        let guide = &pack.shared.video_guides["h3"].system;
        assert_eq!(
            guide.as_bytes(),
            super::super::data::bundled("h3-generic-guide.md").unwrap()
        );
        assert!(guide.starts_with("# MiniMax H3 — DEAS generic guide"));
    }

    /// The node pack's fingerprint scheme (`tools/h3_vendor_fingerprints.py` in
    /// ComfyUI-DaSiWa-Nodes): lower-cased `[a-z0-9_]+` tokens, 12-token windows,
    /// first 16 hex digits of SHA-256 over the space-joined window.
    fn windows(text: &str) -> Vec<String> {
        use sha2::{Digest, Sha256};
        let lower = text.to_lowercase();
        let tokens: Vec<&str> = lower
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .filter(|t| !t.is_empty())
            .collect();
        tokens
            .windows(12)
            .map(|w| {
                let digest = Sha256::digest(w.join(" ").as_bytes());
                digest[..8].iter().map(|b| format!("{b:02x}")).collect()
            })
            .collect()
    }

    fn strings(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            Value::Object(o) => o.values().for_each(|x| strings(x, out)),
            _ => {}
        }
    }

    #[test]
    fn fingerprint_windows_match_the_node_pack_tool() {
        // Same vector as the Python tool: guards the cross-language scheme.
        let w = windows("The quick brown fox jumps over the lazy dog, while the camera tracks it.");
        assert_eq!(w[0], "08c327c12adc9e1e");
        assert_eq!(w.len(), 3);
    }

    #[test]
    fn bundled_forge_data_carries_no_minimax_guide_text() {
        // MiniMax's H3 prompt guides are MiniMax H3 Documentation under the MiniMax H3
        // Community License: one-way fingerprints of their 12-word windows (no guide
        // text) catch a re-export or a paste in any shipped Forge text.
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/h3_vendor_fingerprints.json"
        ))
        .unwrap();
        assert_eq!(fixture["window"], 12);
        let hashes: std::collections::HashSet<&str> = fixture["hashes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(hashes.len() > 1000);
        let dir = bundle_only();
        let mut texts = Vec::new();
        for name in [
            "forge-pack.json",
            "deas-models.json",
            "character_series.json",
        ] {
            let bytes = super::super::data::read(&dir.join(name)).unwrap();
            strings(&serde_json::from_slice(&bytes).unwrap(), &mut texts);
        }
        for name in ["h3-generic-guide.md", "analysis-describe.md"] {
            let bytes = super::super::data::read(&dir.join(name)).unwrap();
            texts.push(String::from_utf8(bytes).unwrap());
        }
        for text in &texts {
            for marker in [
                "Verbatim from h3-",
                "h3-base-official.md",
                "h3-reference-official.md",
                "sliced verbatim from MiniMax",
            ] {
                assert!(
                    !text.contains(marker),
                    "vendor marker {marker:?} in bundled Forge data"
                );
            }
            let hits = windows(text)
                .into_iter()
                .filter(|h| hashes.contains(h.as_str()))
                .count();
            let head: String = text.chars().take(200).collect();
            assert_eq!(hits, 0, "MiniMax guide text in bundled Forge data: {head}");
        }
    }
}
