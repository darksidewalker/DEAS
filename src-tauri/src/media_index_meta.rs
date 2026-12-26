//! Search summary of one media file for the Library index (PLAN L-06 M5): the prompt, model, LoRAs,
//! seed and sampler read from embedded metadata, plus header dimensions and duration. This is an
//! index for search and facets only; restoring settings keeps using the full Studio parser
//! (`src/lib/imageMetadata.ts`), which never reads from this summary.
use serde_json::{Map, Value};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const MAX_PROMPT: usize = 16 * 1024;
const MAX_NAME: usize = 512;
const MAX_LORAS: usize = 64;
const MAX_HEADER: usize = 1024 * 1024;
const MAX_MOOV: u64 = 32 * 1024 * 1024;

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Summary {
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub loras: Vec<String>,
    /// Text: ComfyUI seeds reach 2^64 - 1, past SQLite's signed integers.
    pub seed: Option<String>,
    pub sampler: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
}

fn clip(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_owned())
}

fn name(value: &Value) -> Option<String> {
    value.as_str().and_then(|s| clip(s, MAX_NAME))
}

fn number(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.trim().is_empty() && s.trim().parse::<f64>().is_ok() => {
            Some(s.trim().to_owned())
        }
        _ => None,
    }
}

fn push_lora(loras: &mut Vec<String>, lora: String) {
    if loras.len() < MAX_LORAS && !loras.contains(&lora) {
        loras.push(lora);
    }
}

/// Embedded entries from `media_metadata::read_metadata` → summary. Literal ComfyUI graph values
/// win for model, seed and sampler (like Studio's parser); the saver's executed prompt text wins
/// over a graph literal (wildcards resolve at run time).
pub(crate) fn summarize(entries: &[(String, String)]) -> Summary {
    let mut parameters = Summary::default();
    let mut graph = Summary::default();
    let (mut have_parameters, mut have_graph) = (false, false);
    for (key, value) in entries {
        match key.to_ascii_lowercase().as_str() {
            "parameters" | "usercomment" | "imagedescription" if !have_parameters => {
                if let Some(found) = parse_json(value)
                    .as_ref()
                    .and_then(|v| v.get("sui_image_params"))
                    .and_then(Value::as_object)
                    .map(swarm)
                    .or_else(|| a1111(value))
                {
                    parameters = found;
                    have_parameters = true;
                }
            }
            "prompt" if !have_graph => {
                if let Some(found) = parse_json(value)
                    .as_ref()
                    .and_then(Value::as_object)
                    .and_then(comfy)
                {
                    graph = found;
                    have_graph = true;
                }
            }
            _ => {}
        }
    }
    // The saver's `<lora:name>` is the graph's `Folder/name.safetensors` without folder and extension.
    let stem = |name: &str| {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        file.strip_suffix(".safetensors")
            .or_else(|| file.strip_suffix(".gguf"))
            .unwrap_or(file)
            .to_lowercase()
    };
    let mut loras = graph.loras.clone();
    for lora in parameters.loras {
        if !graph.loras.iter().any(|g| stem(g) == stem(&lora)) {
            push_lora(&mut loras, lora);
        }
    }
    Summary {
        prompt: parameters.prompt.or(graph.prompt),
        model: graph.model.or(parameters.model),
        loras,
        seed: graph.seed.or(parameters.seed),
        sampler: graph.sampler.or(parameters.sampler),
        width: parameters.width.or(graph.width),
        height: parameters.height.or(graph.height),
        duration: None,
    }
}

/// Legacy Python savers wrote bare `NaN`; replace only unquoted tokens (same rule as the Studio parser).
fn parse_json(text: &str) -> Option<Value> {
    if text.len() > 2 * 1024 * 1024 {
        return None;
    }
    if let Ok(value) = serde_json::from_str(text) {
        return Some(value);
    }
    if !text.contains("NaN") {
        return None;
    }
    let bytes = text.as_bytes();
    let (mut out, mut quoted, mut escaped, mut i) =
        (String::with_capacity(text.len()), false, false, 0);
    while i < bytes.len() {
        let c = bytes[i];
        let before = if i == 0 { b' ' } else { bytes[i - 1] };
        let after = bytes.get(i + 3).copied().unwrap_or(b' ');
        if !quoted
            && text[i..].starts_with("NaN")
            && (before.is_ascii_whitespace() || b"[:,".contains(&before))
            && (after.is_ascii_whitespace() || b",]}".contains(&after))
        {
            out.push_str("null");
            i += 3;
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
        if escaped {
            escaped = false;
        } else if quoted && c == b'\\' {
            escaped = true;
        } else if c == b'"' {
            quoted = !quoted;
        }
    }
    serde_json::from_str(&out).ok()
}

/// `<lora:name:weight>` tags; the prompt keeps its words.
fn lora_tags(prompt: &str, loras: &mut Vec<String>) -> String {
    let mut text = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(start) = rest.to_ascii_lowercase().find("<lora:") {
        text.push_str(&rest[..start]);
        let body = &rest[start + 6..];
        let Some(end) = body.find('>') else {
            text.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let parts: Vec<&str> = body[..end].split(':').collect();
        let weighted = parts.len() > 1 && parts[parts.len() - 1].trim().parse::<f64>().is_ok();
        let lora = if weighted {
            parts[..parts.len() - 1].join(":")
        } else {
            parts.join(":")
        };
        if let Some(lora) = clip(&lora, MAX_NAME) {
            push_lora(loras, lora);
        }
        rest = &body[end + 1..];
    }
    text.push_str(rest);
    text
}

/// `Key: value, Key: "quoted, value"` pairs of an A1111 settings line.
fn settings_line(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(colon) = rest.find(": ") {
        let key = rest[..colon]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_owned();
        let after = &rest[colon + 2..];
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let mut end = None;
            let mut escaped = false;
            for (i, c) in quoted.char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    end = Some(i);
                    break;
                }
            }
            match end {
                Some(end) => (quoted[..end].replace("\\\"", "\""), &quoted[end + 1..]),
                None => (quoted.to_owned(), ""),
            }
        } else {
            match after.find(", ") {
                Some(end) => (after[..end].to_owned(), &after[end..]),
                None => (after.to_owned(), ""),
            }
        };
        out.push((key, value.trim().to_owned()));
        rest = next.trim_start_matches(',').trim_start();
    }
    out
}

fn a1111(text: &str) -> Option<Summary> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| {
        l.strip_prefix("Steps:")
            .is_some_and(|r| r.trim_start().starts_with(|c: char| c.is_ascii_digit()))
    })?;
    let fields = settings_line(lines[at]);
    let field = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let head = lines[..at].join("\n");
    let positive = head.split("Negative prompt:").next().unwrap_or("");
    let mut loras = Vec::new();
    let prompt = lora_tags(positive, &mut loras);
    let size = field("Size").and_then(|s| s.split_once('x'));
    Some(Summary {
        prompt: clip(&prompt, MAX_PROMPT),
        model: field("Model").and_then(|m| clip(m, MAX_NAME)),
        loras,
        seed: field("Seed").and_then(|s| number(&Value::String(s.into()))),
        sampler: field("Sampler").and_then(|s| clip(s, MAX_NAME)),
        width: size.and_then(|(w, _)| w.trim().parse().ok()),
        height: size.and_then(|(_, h)| h.trim().parse().ok()),
        duration: None,
    })
}

fn swarm(p: &Map<String, Value>) -> Summary {
    let mut loras = Vec::new();
    match p.get("loras") {
        Some(Value::String(s)) => s
            .split(',')
            .filter_map(|l| clip(l, MAX_NAME))
            .for_each(|l| push_lora(&mut loras, l)),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(name)
            .for_each(|l| push_lora(&mut loras, l)),
        _ => {}
    }
    let dim = |key: &str| {
        p.get(key)
            .and_then(number)
            .and_then(|n| n.parse::<f64>().ok())
            .filter(|n| *n > 0.0 && *n < 1e6)
            .map(|n| n as u32)
    };
    Summary {
        prompt: p
            .get("prompt")
            .and_then(Value::as_str)
            .and_then(|s| clip(s, MAX_PROMPT)),
        model: p.get("model").and_then(name),
        loras,
        seed: p.get("seed").and_then(number),
        sampler: p.get("sampler").and_then(name),
        width: dim("width"),
        height: dim("height"),
        duration: None,
    }
}

const SAMPLERS: [&str; 4] = [
    "KSampler",
    "KSamplerAdvanced",
    "SamplerCustomAdvanced",
    "SamplerCustom",
];
const LOADERS: [&str; 4] = [
    "CheckpointLoaderSimple",
    "CheckpointLoader",
    "UNETLoader",
    "UnetLoaderGGUF",
];
const LORAS: [&str; 2] = ["LoraLoader", "LoraLoaderModelOnly"];

/// Literal inputs along the known compiler wiring of a ComfyUI API graph; nothing is evaluated.
fn comfy(graph: &Map<String, Value>) -> Option<Summary> {
    let node = |link: Option<&Value>| -> Option<&Map<String, Value>> {
        let pair = link?.as_array()?;
        if pair.len() != 2 || !pair[1].is_u64() {
            return None;
        }
        graph.get(pair[0].as_str()?)?.as_object()
    };
    let kind = |n: &Map<String, Value>| {
        n.get("class_type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let inputs = |n: &Map<String, Value>| {
        n.get("inputs")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    let mut keys: Vec<&String> = graph.keys().collect();
    keys.sort();
    let nodes: Vec<&Map<String, Value>> = keys
        .iter()
        .filter_map(|k| graph.get(*k)?.as_object())
        .collect();
    if !nodes.iter().any(|n| n.contains_key("class_type")) {
        return None;
    }
    let mut summary = Summary::default();
    let sampler = nodes
        .iter()
        .find(|n| SAMPLERS.contains(&kind(n).as_str()))
        .copied();
    if let Some(sampler) = sampler {
        let i = inputs(sampler);
        let custom = kind(sampler).starts_with("SamplerCustom");
        let guider = node(i.get("guider")).map(inputs).unwrap_or_default();
        // Model chain: LoRAs on the way, the loader at the end.
        let mut model = if custom && i.get("model").is_none() {
            guider.get("model").cloned()
        } else {
            i.get("model").cloned()
        };
        for _ in 0..64 {
            let Some(n) = node(model.as_ref()) else { break };
            let p = inputs(n);
            let class = kind(n);
            if LOADERS.contains(&class.as_str()) {
                summary.model = p.get("ckpt_name").or(p.get("unet_name")).and_then(name);
                break;
            }
            if LORAS.contains(&class.as_str()) {
                if let Some(lora) = p.get("lora_name").and_then(name) {
                    push_lora(&mut summary.loras, lora);
                }
            }
            model = if class == "MiniMaxH3Director" {
                p.get("ref2va_model").or(p.get("fl2va_model")).cloned()
            } else {
                p.get("model").cloned()
            };
        }
        summary.loras.reverse();
        summary.seed = if custom {
            node(i.get("noise"))
                .map(inputs)
                .and_then(|n| n.get("noise_seed").and_then(number))
                .or_else(|| i.get("noise_seed").and_then(number))
        } else {
            i.get("seed").or(i.get("noise_seed")).and_then(number)
        };
        summary.sampler = if custom {
            let mut select = node(i.get("sampler"));
            if select.is_some_and(|s| kind(s).contains("LyingSigma")) {
                select = select.and_then(|s| node(inputs(s).get("sampler")));
            }
            select.and_then(|s| inputs(s).get("sampler_name").and_then(name))
        } else {
            i.get("sampler_name").and_then(name)
        };
        let positive = if custom {
            guider
                .get("positive")
                .or(guider.get("conditioning"))
                .or(i.get("positive"))
                .cloned()
        } else {
            i.get("positive").cloned()
        };
        summary.prompt = text_of(graph, positive.as_ref(), 0).and_then(|t| clip(&t, MAX_PROMPT));
    }
    if summary.model.is_none() {
        summary.model = nodes
            .iter()
            .find(|n| LOADERS.contains(&kind(n).as_str()))
            .and_then(|n| {
                let p = inputs(n);
                p.get("ckpt_name").or(p.get("unet_name")).and_then(name)
            });
    }
    if sampler.is_none() {
        for n in nodes.iter().filter(|n| LORAS.contains(&kind(n).as_str())) {
            if let Some(lora) = inputs(n).get("lora_name").and_then(name) {
                push_lora(&mut summary.loras, lora);
            }
        }
    }
    if summary.prompt.is_none() {
        // Fallback: the longest literal prompt of a known encoder.
        summary.prompt = nodes
            .iter()
            .filter_map(|n| {
                let p = inputs(n);
                match kind(n).as_str() {
                    "CLIPTextEncode" => p.get("text").and_then(Value::as_str).map(str::to_owned),
                    "TextEncodeQwenImage21"
                    | "DEAS_ImagePromptEncode"
                    | "TextEncodeMageFlowEdit"
                    | "MiniMaxH3Director" => {
                        p.get("prompt").and_then(Value::as_str).map(str::to_owned)
                    }
                    _ => None,
                }
            })
            .max_by_key(String::len)
            .and_then(|t| clip(&t, MAX_PROMPT));
    }
    let dims = nodes.iter().find_map(|n| {
        let class = kind(n);
        if !(class.contains("Latent") || class == "MiniMaxH3Director") {
            return None;
        }
        let p = inputs(n);
        Some((p.get("width")?.as_u64()?, p.get("height")?.as_u64()?))
    });
    if let Some((w, h)) = dims.filter(|(w, h)| *w > 0 && *h > 0 && *w < 1 << 20 && *h < 1 << 20) {
        summary.width = Some(w as u32);
        summary.height = Some(h as u32);
    }
    Some(summary)
}

fn text_of(graph: &Map<String, Value>, link: Option<&Value>, depth: usize) -> Option<String> {
    if depth >= 64 {
        return None;
    }
    let pair = link?.as_array()?;
    let port = pair.get(1)?.as_u64()?;
    let n = graph.get(pair.first()?.as_str()?)?.as_object()?;
    let p = n.get("inputs")?.as_object()?;
    match n.get("class_type")?.as_str()? {
        "CLIPTextEncode" if port == 0 => p.get("text")?.as_str().map(str::to_owned),
        "TextEncodeQwenImage21" | "DEAS_ImagePromptEncode" | "TextEncodeMageFlowEdit"
            if port <= 1 =>
        {
            p.get(if port == 1 {
                "negative_prompt"
            } else {
                "prompt"
            })?
            .as_str()
            .map(str::to_owned)
        }
        "LTXVConditioning" | "LTXVAddGuide" | "WanImageToVideo" | "WanFirstLastFrameToVideo"
            if port <= 1 =>
        {
            text_of(
                graph,
                p.get(if port == 1 { "negative" } else { "positive" }),
                depth + 1,
            )
        }
        "unCLIPConditioning" => text_of(graph, p.get("conditioning"), depth + 1),
        "MiniMaxH3AddGuide" => text_of(graph, p.get("positive"), depth + 1),
        "MiniMaxH3DirectorGuide" => {
            let guide = p.get("guide")?.as_array()?;
            let d = graph.get(guide.first()?.as_str()?)?.as_object()?;
            (d.get("class_type")?.as_str()? == "MiniMaxH3Director")
                .then(|| d.get("inputs")?.get("prompt")?.as_str().map(str::to_owned))
                .flatten()
        }
        _ => None,
    }
}

// ── header probes (bounded reads, no decoding) ─────────────────────────────

fn read_at(file: &mut File, at: u64, len: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = vec![0; len];
    let mut filled = 0;
    while filled < len {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return None,
        }
    }
    buf.truncate(filled);
    Some(buf)
}
fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32)
}
fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32)
}
fn le24(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16)
}
fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Pixel size and playing time from the container header; `None` where the format is not probed.
pub(crate) fn probe(path: &Path) -> (Option<(u32, u32)>, Option<f64>) {
    let Ok(mut file) = File::open(path) else {
        return (None, None);
    };
    let Some(head) = read_at(&mut file, 0, 64) else {
        return (None, None);
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let dims = |w: Option<u32>, h: Option<u32>| match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => None,
    };
    if head.starts_with(b"\x89PNG\r\n\x1a\n") && head.get(12..16) == Some(b"IHDR") {
        return (dims(be32(&head, 16), be32(&head, 20)), None);
    }
    if head.starts_with(b"GIF8") {
        return (dims(le16(&head, 6), le16(&head, 8)), None);
    }
    if head.starts_with(b"\xff\xd8") {
        return (jpeg(&mut file), None);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        let found = match head.get(12..16) {
            Some(b"VP8X") => dims(
                le24(&head, 24).map(|v| v + 1),
                le24(&head, 27).map(|v| v + 1),
            ),
            Some(b"VP8L") => head.get(21..25).and_then(|b| {
                dims(
                    Some(1 + (b[0] as u32 | ((b[1] & 0x3f) as u32) << 8)),
                    Some(
                        1 + ((b[1] >> 6) as u32
                            | (b[2] as u32) << 2
                            | ((b[3] & 0x0f) as u32) << 10),
                    ),
                )
            }),
            Some(b"VP8 ") => dims(
                le16(&head, 26).map(|v| v & 0x3fff),
                le16(&head, 28).map(|v| v & 0x3fff),
            ),
            _ => None,
        };
        return (found, None);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        return (None, wav(&mut file, size));
    }
    if head.starts_with(b"fLaC") {
        // STREAMINFO is the first metadata block: sample rate (20 bits) and total samples (36 bits).
        let duration = (|| {
            let b = head.get(8..)?;
            let rate =
                (*b.get(10)? as u32) << 12 | (*b.get(11)? as u32) << 4 | (*b.get(12)? as u32) >> 4;
            let total = ((*b.get(13)? & 0x0f) as u64) << 32 | be32(b, 14)? as u64;
            (rate > 0 && total > 0).then(|| total as f64 / rate as f64)
        })();
        return (None, duration);
    }
    if head.get(4..8) == Some(b"ftyp") {
        return mp4(&mut file, size);
    }
    (None, None)
}

fn jpeg(file: &mut File) -> Option<(u32, u32)> {
    let b = read_at(file, 0, MAX_HEADER)?;
    let mut at = 2;
    while at + 9 < b.len() {
        if b[at] != 0xff {
            return None;
        }
        let marker = b[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        if (0xd0..=0xd9).contains(&marker) || marker == 0x01 {
            at += 2;
            continue;
        }
        let len = be16(&b, at + 2)? as usize;
        if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
            let (h, w) = (be16(&b, at + 5)?, be16(&b, at + 7)?);
            return (w > 0 && h > 0).then_some((w, h));
        }
        at += 2 + len;
    }
    None
}

fn wav(file: &mut File, size: u64) -> Option<f64> {
    let (mut at, mut rate) = (12u64, None);
    for _ in 0..64 {
        if at + 8 > size {
            break;
        }
        let header = read_at(file, at, 8)?;
        let len = le32(&header, 4)? as u64;
        match &header[..4] {
            b"fmt " => rate = le32(&read_at(file, at + 8, 16)?, 8),
            b"data" => {
                return rate
                    .filter(|r| *r > 0)
                    .map(|r| len.min(size - at - 8) as f64 / r as f64)
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    None
}

/// `moov/mvhd` duration and the first `trak/tkhd` with a picture size; `moov` larger than 32 MiB is skipped.
fn mp4(file: &mut File, size: u64) -> (Option<(u32, u32)>, Option<f64>) {
    let boxes = |data: &[u8]| -> Vec<([u8; 4], usize, usize)> {
        let mut out = Vec::new();
        let mut at = 0usize;
        while at + 8 <= data.len() && out.len() < 4096 {
            let len = be32(data, at).unwrap_or(0) as usize;
            let (body, end) = match len {
                1 => match be64(data, at + 8) {
                    Some(l) => (at + 16, at.saturating_add(l as usize)),
                    None => break,
                },
                0 => (at + 8, data.len()),
                l => (at + 8, at.saturating_add(l)),
            };
            if end < body || end > data.len() {
                break;
            }
            out.push((data[at + 4..at + 8].try_into().unwrap(), body, end));
            at = end;
        }
        out
    };
    let mut at = 0u64;
    let mut moov = None;
    for _ in 0..4096 {
        if at + 8 > size {
            break;
        }
        let Some(header) = read_at(file, at, 16) else {
            break;
        };
        let mut len = be32(&header, 0).unwrap_or(0) as u64;
        let mut body = at + 8;
        if len == 1 {
            len = be64(&header, 8).unwrap_or(0);
            body = at + 16;
        } else if len == 0 {
            len = size - at;
        }
        if len < body - at || at.saturating_add(len) > size {
            break;
        }
        if &header[4..8] == b"moov" {
            if len - (body - at) <= MAX_MOOV {
                moov = read_at(file, body, (len - (body - at)) as usize);
            }
            break;
        }
        at += len;
    }
    let Some(moov) = moov else {
        return (None, None);
    };
    let mut duration = None;
    let mut dims = None;
    for (kind, body, end) in boxes(&moov) {
        let data = &moov[body..end];
        match &kind {
            b"mvhd" => {
                let (scale, length) = if data.first() == Some(&1) {
                    (be32(data, 20), be64(data, 24))
                } else {
                    (be32(data, 12), be32(data, 16).map(u64::from))
                };
                if let (Some(scale), Some(length)) = (scale, length) {
                    if scale > 0 && length > 0 && length != u32::MAX as u64 && length != u64::MAX {
                        duration = Some(length as f64 / scale as f64);
                    }
                }
            }
            b"trak" if dims.is_none() => {
                for (inner, b, e) in boxes(data) {
                    if &inner != b"tkhd" {
                        continue;
                    }
                    let tkhd = &data[b..e];
                    let at = if tkhd.first() == Some(&1) { 88 } else { 76 };
                    if let (Some(w), Some(h)) = (be32(tkhd, at), be32(tkhd, at + 4)) {
                        let (w, h) = (w >> 16, h >> 16);
                        if w > 0 && h > 0 {
                            dims = Some((w, h));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (dims, duration)
}
