//! Mechanical repairs to a written prompt, applied after the model answers.
//!
//! Ported from PromptForge (server/positive.mjs, negative.mjs, parens.mjs,
//! tagspacing.mjs, aspect.mjs and the comma tidy in handleGenerate). Each rule
//! is one the prompt files already state; code enforces it because a model,
//! measured, does not. Nothing here judges which tags are good — length,
//! order and choice stay with the prompt files.

use std::collections::HashSet;

fn split(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect()
}

/// The items of a tag list, with `(a, b:1.3)` as one item: cut at its commas, taking one tag
/// out would leave a bracket without its partner and move the weight to other tags.
pub fn split_groups(text: &str) -> Vec<String> {
    let pieces = split(text);
    let mut out = vec![];
    let mut i = 0;
    while i < pieces.len() {
        let mut end = i;
        if pieces[i].starts_with('(') {
            let mut depth = 0;
            for (j, piece) in pieces.iter().enumerate().skip(i) {
                depth += open_brackets(piece);
                if depth <= 0 {
                    if depth == 0 && piece.ends_with(')') {
                        end = j;
                    }
                    break;
                }
            }
        }
        out.push(pieces[i..=end].join(", "));
        i = end + 1;
    }
    out
}

/// Brackets a piece opens minus those it closes. `\(` is text, and so is a face like `:)`.
fn open_brackets(piece: &str) -> i32 {
    if !piece.starts_with('(') && !piece.contains(char::is_alphanumeric) && !brackets_only(piece) {
        return 0;
    }
    let mut depth = 0;
    let mut escaped = false;
    for c in piece.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// A comma list with only the tags `keep` wants. A group keeps its brackets and its weight.
pub fn filter_tags(text: &str, keep: &mut dyn FnMut(&str) -> bool) -> String {
    let mut kept = vec![];
    for item in split_groups(text) {
        if !item.contains(',') {
            if keep(&item) {
                kept.push(item);
            }
            continue;
        }
        let body = &item[1..item.len() - 1];
        let (inner, weight) = match body.rfind(':') {
            Some(colon) if is_weight(body) => body.split_at(colon),
            _ => (body, ""),
        };
        let inner = filter_tags(inner, keep);
        if !inner.is_empty() {
            kept.push(format!("({inner}{weight})"));
        }
    }
    kept.join(", ")
}

/// Every single tag, those inside a group too.
pub fn tags(text: &str) -> Vec<String> {
    let mut out = vec![];
    filter_tags(text, &mut |tag| {
        out.push(tag.to_string());
        true
    });
    out
}

fn brackets_only(t: &str) -> bool {
    t.chars().all(|c| "()[]{}".contains(c) || c.is_whitespace())
}

/// What tells one face from another: `>_<`, `:)` and `:(` are nothing without their signs.
pub fn face_key(tag: &str) -> String {
    let t = tag.trim().to_lowercase();
    if brackets_only(&t) {
        return String::new();
    }
    t.strip_prefix('(')
        .and_then(|b| b.strip_suffix(')'))
        .map(String::from)
        .unwrap_or(t)
}

/// `<lora:my_style:0.8>` at the start of the text: its length. The name is a file name.
fn lora(text: &str) -> Option<usize> {
    let inner = &text.strip_prefix('<')?[..text.find('>')? - 1];
    (inner.starts_with(|c: char| c.is_ascii_alphabetic())
        && inner.contains(':')
        && !inner.contains(','))
    .then_some(inner.len() + 2)
}

/// A tag reduced to what two spellings of one concept share: lowercase, one
/// layer of `(tag:1.3)` weight removed, no brackets, `_` and space alike.
pub fn normalise_tag(tag: &str) -> String {
    let mut t = tag.trim().to_lowercase();
    if let Some(inner) = unweighted(&t) {
        t = inner.to_string();
    }
    if !t.contains(char::is_alphanumeric) {
        return face_key(&t);
    }
    let t: String = t.chars().filter(|c| !"()[]{}".contains(*c)).collect();
    t.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `(tag:1.30)` -> `tag`; None when the text is not one weight expression (`(:3)` is a face).
fn unweighted(t: &str) -> Option<&str> {
    let body = t.strip_prefix('(')?.strip_suffix(')')?;
    let colon = body.rfind(':')?;
    let number = body[colon + 1..].trim_start();
    (!body[..colon].trim().is_empty()
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit() || c == '.'))
    .then(|| &body[..colon])
}

fn tag_set<'a>(sources: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    let mut set: HashSet<String> = sources
        .into_iter()
        .flat_map(tags)
        .map(|t| normalise_tag(&t))
        .collect();
    set.remove("");
    set
}

/// Repeated commas and missing spaces after them. Not before a quote or a
/// digit: `"Wait," she says` and `1,000` are already right.
pub fn tidy_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ',' {
            // `,  ,  ,` -> `,`
            let mut j = i + 1;
            loop {
                let mut k = j;
                while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                    k += 1;
                }
                if k < chars.len() && chars[k] == ',' {
                    j = k + 1;
                } else {
                    break;
                }
            }
            while out.ends_with([' ', '\t']) {
                out.pop();
            }
            out.push(',');
            if let Some(&next) = chars.get(j) {
                if !next.is_whitespace()
                    && !"\"'\u{201d}\u{2019}".contains(next)
                    && !next.is_ascii_digit()
                {
                    out.push(' ');
                }
            }
            i = j;
            continue;
        }
        if (c == ' ' || c == '\t') && out.ends_with([' ', '\t']) {
            i += 1;
            continue;
        }
        out.push(if c == '\t' { ' ' } else { c });
        i += 1;
    }
    // Whitespace (including a newline) before a comma.
    let mut tidy = String::with_capacity(out.len());
    for c in out.chars() {
        if c == ',' {
            while tidy.ends_with(char::is_whitespace) {
                tidy.pop();
            }
        }
        tidy.push(c);
    }
    tidy
}

/// Anima's prose half is comma separated too; a long or capitalised item is a
/// sentence, and everything after it is left alone.
pub fn looks_like_prose(item: &str) -> bool {
    let words = item.split_whitespace().count();
    words >= 8 || (words >= 5 && item.trim().starts_with(|c: char| c.is_ascii_uppercase()))
}

pub struct Positive {
    pub text: String,
    pub duplicates: Vec<String>,
    pub invented: Vec<String>,
    pub leaked: Vec<String>,
}

/// Duplicate tags, invented `name_(series)` tags the database does not hold,
/// and a setting's own name written back as a tag (`leaked`, from
/// [`detail_label_tags`]). Only parenthesised unknowns go: most of a good
/// prompt is not danbooru vocabulary, and that shape is the one nobody writes
/// outside booru tags. Anything the person typed (`protected`) is spared; a
/// setting's name also when it stands inside a sentence of theirs.
pub fn clean_positive(
    positive: &str,
    known: Option<&dyn Fn(&str) -> bool>,
    protected: &[&str],
    leaked_tags: &HashSet<String>,
) -> Positive {
    let spared = tag_set(protected.iter().copied());
    let mut seen = HashSet::new();
    let (mut duplicates, mut invented, mut leaked) = (vec![], vec![], vec![]);
    let mut in_prose = false;
    let text = filter_tags(positive, &mut |raw| {
        if in_prose || looks_like_prose(raw) {
            in_prose = true;
            return true;
        }
        let key = normalise_tag(raw);
        if key.is_empty() {
            return false;
        }
        if seen.contains(&key) {
            duplicates.push(raw.to_string());
            return false;
        }
        // Told "Detail level 5 of 10 - Standard.", Illustrious sometimes ends
        // its list with `standard detail`. Exact items only; prose is above.
        if leaked_tags.contains(&key) && !protected.iter().any(|p| says(p, &key)) {
            leaked.push(raw.to_string());
            return false;
        }
        // Tested on the raw form (normalise strips brackets) and looked up
        // without its weight and Anima's `\(` escaping, or every such character is a miss.
        if let Some(known) = known {
            let bare = unweighted(raw).unwrap_or(raw).trim();
            if !spared.contains(&key)
                && names_a_series(bare)
                && !known(&bare.replace("\\(", "(").replace("\\)", ")"))
            {
                invented.push(raw.to_string());
                return false;
            }
        }
        seen.insert(key);
        true
    });
    Positive {
        text,
        duplicates,
        invented,
        leaked,
    }
}

/// `phrase` (normalised) as whole words anywhere in `text`.
fn says(text: &str, phrase: &str) -> bool {
    let words = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    format!(" {words} ").contains(&format!(" {phrase} "))
}

/// The phrases a detail level's name turns into when a model writes it back
/// as a tag: "<label> detail", "<label> details" and "<label> detail level",
/// for every label on the model's `detail_levels` ladder, normalised the way
/// [`clean_positive`] compares. A label that already says "detail" (Very
/// detailed) is left out: `very detailed` is a quality phrase people write on
/// purpose.
pub fn detail_label_tags(levels: Option<&serde_json::Value>) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(table) = levels.and_then(serde_json::Value::as_object) else {
        return out;
    };
    for entry in table.values() {
        let label = entry
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if label.is_empty() || label.contains("detail") {
            continue;
        }
        for form in [
            format!("{label} detail"),
            format!("{label} details"),
            format!("{label} detail level"),
        ] {
            let key = normalise_tag(&form);
            if !key.is_empty() {
                out.insert(key);
            }
        }
    }
    out
}

/// `name (series)`: not `(rain)`, which is only emphasis, and not `cat ears (cute:1.3)`.
fn names_a_series(tag: &str) -> bool {
    let Some((name, inner)) = tag.strip_suffix(')').and_then(|t| t.rsplit_once('(')) else {
        return false;
    };
    name.contains(char::is_alphanumeric) && !inner.contains(')') && !is_weight(inner)
}

pub struct Negative {
    pub text: String,
    pub duplicates: Vec<String>,
    pub contradictions: Vec<String>,
    /// Kept: danbooru's labels are not what a community checkpoint understands.
    pub unknown: Vec<String>,
}

/// Duplicates and anything the positive asked for. Unknown tags are reported,
/// never removed.
pub fn clean_negative(
    negative: &str,
    positives: &[&str],
    known: Option<&dyn Fn(&str) -> bool>,
    protected: &[&str],
) -> Negative {
    let banned = tag_set(positives.iter().copied());
    let spared = tag_set(protected.iter().copied());
    let mut seen = HashSet::new();
    let mut out = Negative {
        text: String::new(),
        duplicates: vec![],
        contradictions: vec![],
        unknown: vec![],
    };
    out.text = filter_tags(negative, &mut |raw| {
        let key = normalise_tag(raw);
        if key.is_empty() {
            return false;
        }
        if banned.contains(&key) {
            out.contradictions.push(raw.to_string());
            return false;
        }
        if seen.contains(&key) {
            out.duplicates.push(raw.to_string());
            return false;
        }
        if let Some(known) = known {
            if !spared.contains(&key) && !known(&key) {
                out.unknown.push(raw.to_string());
            }
        }
        seen.insert(key);
        true
    });
    out
}

/// Put back the model's `negative_defaults` it left out, first, except any the
/// positive asked for.
pub fn ensure_defaults(
    negative: &str,
    defaults: &str,
    positives: &[&str],
) -> (String, Vec<String>) {
    let mut present = tag_set([negative]);
    let banned = tag_set(positives.iter().copied());
    let mut missing = vec![];
    let restored = filter_tags(defaults, &mut |raw| {
        let key = normalise_tag(raw);
        if key.is_empty() || banned.contains(&key) || !present.insert(key) {
            return false;
        }
        missing.push(raw.to_string());
        true
    });
    if missing.is_empty() {
        return (negative.to_string(), missing);
    }
    let text = std::iter::once(restored.as_str())
        .chain(split(negative))
        .collect::<Vec<_>>()
        .join(", ");
    (text, missing)
}

/// Keep the floor and at most `max` tags the model added on top of it.
pub fn cap_extras(negative: &str, floor: &str, max: usize) -> (String, Vec<String>) {
    let floor = tag_set([floor]);
    let (mut dropped, mut extras) = (vec![], 0);
    let text = filter_tags(negative, &mut |raw| {
        if floor.contains(&normalise_tag(raw)) {
            return true;
        }
        if extras < max {
            extras += 1;
            return true;
        }
        dropped.push(raw.to_string());
        false
    });
    (text, dropped)
}

/// Escape every parenthesis pair that is not a weight, so `makima (chainsaw
/// man)` stays a name instead of a weight that lost its number. Last of all:
/// nothing may reason about tags after this turns them into generator syntax.
pub fn escape_literal_parens(text: &str) -> (String, Vec<String>) {
    if !text.contains('(') {
        return (text.to_string(), vec![]);
    }
    let mut escaped = vec![];
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\\' && (rest[1..].starts_with('(') || rest[1..].starts_with(')')) {
            out.push_str(&rest[..2]);
            rest = &rest[2..];
            continue;
        }
        if let Some(len) = lora(rest) {
            out.push_str(&rest[..len]);
            rest = &rest[len..];
            continue;
        }
        if c != '(' {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let Some(close) = rest[1..].find(')').map(|i| i + 1) else {
            out.push(c);
            rest = &rest[1..];
            continue;
        };
        let inner = &rest[1..close];
        if inner.contains('(') {
            out.push(c);
            rest = &rest[1..];
            continue;
        }
        if is_weight(inner) {
            out.push_str(&rest[..=close]);
        } else {
            escaped.push(format!("({inner})"));
            out.push_str(&format!("\\({inner}\\)"));
        }
        rest = &rest[close + 1..];
    }
    (out, escaped)
}

/// `chibi:2` and `glitch:1.5` are weights; `nier:automata` is a name.
fn is_weight(inner: &str) -> bool {
    let Some(colon) = inner.rfind(':') else {
        return false;
    };
    let n = inner[colon + 1..].trim();
    let mut parts = n.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let frac = parts.next();
    !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()))
}

/// Underscores between word characters become spaces, tag by tag, on a model
/// that wants spaces. Emoticons (`o_o`), score tags and anything the person
/// typed keep theirs.
pub fn space_underscores(text: &str, protected: &[&str]) -> (String, usize) {
    let kept: HashSet<String> = protected
        .iter()
        .flat_map(|p| p.split(','))
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let mut changed = 0;
    let pieces: Vec<String> = text
        .split(',')
        .map(|piece| {
            let tag = piece.trim();
            if !tag.contains('_')
                || kept.contains(&tag.to_lowercase())
                || is_score(tag)
                || is_emoticon(tag)
            {
                return piece.to_string();
            }
            let chars: Vec<char> = piece.chars().collect();
            let variable = in_variable(&chars);
            let spaced: String = chars
                .iter()
                .enumerate()
                .map(|(i, &c)| {
                    // A prompt variable (`$Species_Kemonomimi`) or a LoRA is a name, not a tag.
                    if variable[i] {
                        return c;
                    }
                    let before = i.checked_sub(1).map(|j| chars[j]);
                    let after = chars.get(i + 1).copied();
                    let left = before.is_some_and(|b| b.is_alphanumeric() || b == ')' || b == '\\');
                    let right = after.is_some_and(|a| a.is_alphanumeric() || a == '(' || a == '\\');
                    if c == '_' && left && right {
                        ' '
                    } else {
                        c
                    }
                })
                .collect();
            if spaced != piece {
                changed += 1;
            }
            spaced
        })
        .collect();
    (pieces.join(","), changed)
}

/// Marks the characters of `$name` / `${name}` prompt-variable tokens (`$$` is a literal)
/// and of `<lora:name:0.8>`.
fn in_variable(chars: &[char]) -> Vec<bool> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut marked = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let rest: String = chars[i..].iter().collect();
            if let Some(len) = lora(&rest) {
                let end = i + rest[..len].chars().count();
                marked[i..end].iter_mut().for_each(|m| *m = true);
                i = end;
                continue;
            }
        }
        if chars[i] != '$' {
            i += 1;
            continue;
        }
        if chars.get(i + 1) == Some(&'$') {
            i += 2;
            continue;
        }
        let start = i + 1 + usize::from(chars.get(i + 1) == Some(&'{'));
        if !chars
            .get(start)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        {
            i += 1;
            continue;
        }
        let mut end = start;
        while end < chars.len() && ident(chars[end]) {
            end += 1;
        }
        marked[i..end].iter_mut().for_each(|m| *m = true);
        i = end;
    }
    marked
}

fn is_score(tag: &str) -> bool {
    let t = tag.strip_prefix('(').unwrap_or(tag).to_lowercase();
    t.strip_prefix("score_")
        .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
}

/// One character (or none) either side of the underscore: a face, not a phrase.
fn is_emoticon(tag: &str) -> bool {
    let t = tag.strip_prefix('(').unwrap_or(tag);
    let t = t.strip_suffix(')').unwrap_or(t);
    let t = t
        .rfind(':')
        .filter(|_| is_weight(t))
        .map_or(t, |at| &t[..at]);
    let Some((left, right)) = t.split_once('_') else {
        return false;
    };
    let side = |s: &str, outer_first: bool| {
        let cs: Vec<char> = s.chars().collect();
        match cs.len() {
            0 => true,
            1 => true,
            2 => {
                let (outer, inner) = if outer_first {
                    (cs[0], cs[1])
                } else {
                    (cs[1], cs[0])
                };
                !outer.is_alphanumeric() && inner.is_alphanumeric()
            }
            _ => false,
        }
    };
    !right.contains('_') && side(left, true) && side(right, false)
}

/// Remove the aspect ratio when it leaked from the controls into the prompt.
/// Only the ratio this request asked for, in the spellings a model writes it;
/// never anything the person typed.
pub fn strip_aspect(body: &str, aspect: &str, protected: &[&str]) -> (String, Vec<String>) {
    let spellings = aspect_spellings(aspect);
    if body.trim().is_empty() || spellings.is_empty() {
        return (body.to_string(), vec![]);
    }
    let guarded = protected
        .iter()
        .map(|t| t.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let protected = |needle: &str| guarded.contains(needle);
    let orientation = remove_ratio(aspect).trim().to_lowercase();
    let mut removed = vec![];
    if body.contains(',') {
        let items: Vec<&str> = body.split(',').collect();
        let norm = |item: &str| {
            let t = item.trim().to_lowercase();
            let t = t.strip_prefix('(').unwrap_or(&t);
            // Only a weight's tail, `:1.2)`: a bare `9_16` keeps its digits.
            let t = if t.ends_with(')') {
                t.trim_end_matches(|c: char| c == ':' || c == ')' || c == '.' || c.is_ascii_digit())
            } else {
                t
            };
            t.trim().to_string()
        };
        let mut drop = HashSet::new();
        for (i, item) in items.iter().enumerate() {
            let n = norm(item);
            if n.is_empty() || !spellings.contains(&n) || protected(&n) {
                continue;
            }
            drop.insert(i);
            for j in [i.wrapping_sub(1), i + 1] {
                if j < items.len()
                    && !orientation.is_empty()
                    && norm(items[j]) == orientation
                    && !protected(&orientation)
                {
                    drop.insert(j);
                }
            }
        }
        if !drop.is_empty() {
            let mut order: Vec<_> = drop.iter().copied().collect();
            order.sort_unstable();
            removed.extend(order.iter().map(|&i| items[i].trim().to_string()));
            let kept: Vec<&str> = items
                .iter()
                .enumerate()
                .filter(|(i, _)| !drop.contains(i))
                .map(|(_, t)| *t)
                .collect();
            let text = split(&kept.join(",")).join(", ");
            return (text, removed);
        }
    }
    // Prose: only `(2:3 portrait)` or a trailing `, 2:3 portrait`.
    let mut out = body.to_string();
    for spelling in &spellings {
        if protected(spelling) {
            continue;
        }
        loop {
            // ASCII only: a full lower-casing can change the length, and `hit` indexes `out`.
            let lower = out.to_ascii_lowercase();
            let hit =
                find_parenthetical(&lower, spelling).or_else(|| find_trailing(&lower, spelling));
            let Some((start, end)) = hit else { break };
            out.replace_range(start..end, "");
            removed.push(spelling.clone());
        }
    }
    if removed.is_empty() {
        (body.to_string(), removed)
    } else {
        (
            out.split_whitespace().collect::<Vec<_>>().join(" "),
            removed,
        )
    }
}

fn find_parenthetical(lower: &str, spelling: &str) -> Option<(usize, usize)> {
    for prefix in ["(in ", "("] {
        let needle = format!("{prefix}{spelling})");
        if let Some(at) = lower.find(&needle) {
            let start = lower[..at].trim_end().len();
            return Some((start, at + needle.len()));
        }
    }
    None
}

fn find_trailing(lower: &str, spelling: &str) -> Option<(usize, usize)> {
    for (at, _) in lower.match_indices([',', ';']) {
        let after = lower[at + 1..].trim_start();
        let after = after.strip_prefix("in ").unwrap_or(after);
        if let Some(rest) = after.strip_prefix(spelling) {
            let rest = rest.trim_start();
            if rest.is_empty() || rest.starts_with(['.', ';', ',']) {
                return Some((at, lower.len() - rest.len()));
            }
        }
    }
    None
}

fn remove_ratio(label: &str) -> String {
    match ratio_in(label) {
        Some((start, end, _)) => format!("{}{}", &label[..start], &label[end..]),
        None => label.to_string(),
    }
}

/// The first `N:M` (spaces allowed around the colon) and its tight form.
fn ratio_in(label: &str) -> Option<(usize, usize, String)> {
    let b = label.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let left = &label[start..i];
            let mut j = i;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            if j < b.len() && b[j] == b':' {
                j += 1;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                let r = j;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j > r {
                    return Some((start, j, format!("{left}:{}", &label[r..j])));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn aspect_spellings(aspect: &str) -> Vec<String> {
    let label = aspect.trim();
    if label.is_empty() {
        return vec![];
    }
    let mut out: Vec<String> = vec![];
    let mut add = |v: String| {
        let t = v.trim().to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    };
    let joined = |s: &str, sep: &str| s.split_whitespace().collect::<Vec<_>>().join(sep);
    add(label.to_string());
    add(joined(label, "_"));
    add(joined(label, "-"));
    if let Some((_, _, tight)) = ratio_in(label) {
        add(tight.clone());
        add(tight.replace(':', "_"));
        add(tight.replace(':', "-"));
        add(tight.replace(':', " "));
        add(format!("{tight} aspect ratio"));
        add(format!("{tight}_aspect_ratio"));
        add(format!("aspect ratio {tight}"));
        let words = remove_ratio(label).trim().to_string();
        if !words.is_empty() {
            add(format!("{tight} {words}"));
            add(format!("{tight}_{}", joined(&words, "_")));
            add(format!("{tight}-{}", joined(&words, "-")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_survives_weights_and_spelling() {
        assert_eq!(normalise_tag("(purple_hair:1.30)"), "purple hair");
        assert_eq!(normalise_tag(" Purple  Hair "), "purple hair");
        assert_eq!(
            normalise_tag("makima_(chainsaw_man)"),
            "makima chainsaw man"
        );
    }

    #[test]
    fn commas_tidied_but_quotes_and_numbers_kept() {
        assert_eq!(tidy_commas("a,, ,b,c"), "a, b, c");
        assert_eq!(tidy_commas("1girl ,solo"), "1girl, solo");
        assert_eq!(tidy_commas("\"Wait,\" she says"), "\"Wait,\" she says");
        assert_eq!(tidy_commas("1,000 lanterns"), "1,000 lanterns");
        assert_eq!(tidy_commas("a  b"), "a b");
    }

    #[test]
    fn positive_drops_duplicates_and_invented_parenthesised_tags() {
        // The 1 Sep 2026 Illustrious output that started positive.mjs.
        let known = |t: &str| {
            matches!(
                t,
                "frieren" | "fern_(sousou_no_frieren)" | "fern (sousou no frieren)"
            )
        };
        let out = clean_positive(
            "masterpiece, frieren, frieren_(frieren), frieren, solo, fern (sousou no frieren)",
            Some(&known),
            &[],
            &HashSet::new(),
        );
        assert_eq!(
            out.text,
            "masterpiece, frieren, solo, fern (sousou no frieren)"
        );
        assert_eq!(out.duplicates, ["frieren"]);
        assert_eq!(out.invented, ["frieren_(frieren)"]);
    }

    #[test]
    fn positive_reads_anima_escapes_and_leaves_prose_alone() {
        let known = |t: &str| t == "shiroko terror (blue archive)";
        let out = clean_positive(
            "1girl, shiroko terror \\(blue archive\\), She walks home through the rain, slowly, slowly, under a grey sky",
            Some(&known),
            &[],
            &HashSet::new(),
        );
        assert!(out.invented.is_empty());
        assert!(out.text.ends_with("slowly, slowly, under a grey sky"));
    }

    #[test]
    fn positive_keeps_modifiers_that_are_five_lowercase_words() {
        let out = clean_positive(
            "1girl, warm highlights and cool shadows, solo, solo",
            None,
            &[],
            &HashSet::new(),
        );
        assert_eq!(out.text, "1girl, warm highlights and cool shadows, solo");
    }

    #[test]
    fn positive_drops_detail_level_names_written_as_tags() {
        let ladder = serde_json::json!({
            "1": { "label": "Bare" }, "5": { "label": "Standard" }, "7": { "label": "Rich" },
            "9": { "label": "Very detailed" }, "10": { "label": "Exhaustive" },
        });
        let leaked = detail_label_tags(Some(&ladder));
        assert!(leaked.contains("standard detail"), "{leaked:?}");
        // A label that already says detailed is left out.
        assert!(!leaked.iter().any(|k| k.contains("very")));

        let out = clean_positive(
            "masterpiece, best quality, 1girl, solo, silver hair, library, standard detail",
            None,
            &[],
            &leaked,
        );
        assert_eq!(
            out.text,
            "masterpiece, best quality, 1girl, solo, silver hair, library"
        );
        assert_eq!(out.leaked, ["standard detail"]);
        // Underscore and plural spellings go too.
        assert_eq!(
            clean_positive("1girl, rich_details, standard_detail", None, &[], &leaked).text,
            "1girl"
        );
        // very detailed stays.
        assert_eq!(
            clean_positive("1girl, very detailed", None, &[], &leaked).text,
            "1girl, very detailed"
        );
        // A leak the person typed themselves is spared.
        assert_eq!(
            clean_positive(
                "1girl, standard detail",
                None,
                &["standard detail"],
                &leaked
            )
            .text,
            "1girl, standard detail"
        );
        // Also when it stood inside a sentence of theirs.
        let castle = |brief| clean_positive("castle, rich detail", None, &[brief], &leaked).text;
        assert_eq!(castle("a castle in rich detail"), "castle, rich detail");
        assert_eq!(castle("a castle, rich in details"), "castle");
        // A refine passes the brief and the change request.
        let asked = ["a castle", "Add rich detail to the walls"];
        let kept = clean_positive("castle, rich detail", None, &asked, &leaked);
        assert_eq!(kept.text, "castle, rich detail");
        // The prose tail is never touched.
        assert!(clean_positive(
            "1girl, A girl drawn with standard detail in the shading.",
            None,
            &[],
            &leaked
        )
        .text
        .contains("standard detail"));
        // No ladder, nothing removed.
        assert!(detail_label_tags(None).is_empty());
        assert_eq!(
            clean_positive("1girl, standard detail", None, &[], &HashSet::new()).text,
            "1girl, standard detail"
        );
    }

    #[test]
    fn negative_drops_repeats_and_positive_contradictions() {
        let out = clean_negative(
            "worst_quality, mage_staff, extra_eyes, floating_eyes, extra_eyes, floating_eyes",
            &["fern, mage_staff"],
            Some(&|t: &str| t != "floating eyes"),
            &[],
        );
        assert_eq!(out.text, "worst_quality, extra_eyes, floating_eyes");
        assert_eq!(out.contradictions, ["mage_staff"]);
        assert_eq!(out.duplicates, ["extra_eyes", "floating_eyes"]);
        assert_eq!(out.unknown, ["floating_eyes"]);
    }

    #[test]
    fn defaults_restored_first_unless_the_positive_wants_them() {
        let (text, added) = ensure_defaults(
            "blurry",
            "worst quality, low quality, text",
            &["1girl, text"],
        );
        assert_eq!(text, "worst quality, low quality, blurry");
        assert_eq!(added, ["worst quality", "low quality"]);
    }

    #[test]
    fn extras_capped_above_the_floor() {
        let (text, dropped) = cap_extras("worst quality, url, link, share", "worst quality", 1);
        assert_eq!(text, "worst quality, url");
        assert_eq!(dropped, ["link", "share"]);
    }

    #[test]
    fn a_default_group_under_one_weight_is_restored_whole_or_not_at_all() {
        let group = "(worst quality, low quality:1.4)";
        let restore = |negative: &str| ensure_defaults(negative, group, &[]).0;
        assert_eq!(
            restore("(worst quality, low quality:1.4), text"),
            format!("{group}, text")
        );
        assert_eq!(restore("text"), format!("{group}, text"));
        assert_eq!(
            restore("worst quality, text"),
            "(low quality:1.4), worst quality, text"
        );
        // One the positive asked for stays out, without breaking the brackets.
        assert_eq!(
            ensure_defaults("text", group, &["low quality"]).0,
            "(worst quality:1.4), text"
        );
    }

    #[test]
    fn a_weighted_tag_is_not_an_invented_character() {
        let known = |t: &str| matches!(t, "1girl" | "chibi" | "saber (fate)");
        let clean = |text: &str| {
            let out = clean_positive(text, Some(&known), &[], &HashSet::new());
            (out.text, out.invented)
        };
        for kept in [
            "1girl, (chibi:2), rain",
            "1girl, (soft light:1.2), (rain)",
            "(saber (fate):1.2), 1girl",
            "saber \\(fate\\), 1girl",
            "1girl, cat ears (cute:1.3)",
        ] {
            assert_eq!(clean(kept), (kept.into(), vec![]));
        }
        // A character the database does not hold still goes, with or without a weight.
        assert_eq!(
            clean("1girl, (madeup (fate):1.2), nobody (fate)"),
            (
                "1girl".into(),
                vec!["(madeup (fate):1.2)".into(), "nobody (fate)".into()]
            )
        );
    }

    #[test]
    fn a_group_under_one_weight_keeps_its_brackets() {
        let known = |t: &str| matches!(t, "chibi" | "saber (fate)");
        let positive = |text: &str| clean_positive(text, Some(&known), &[], &HashSet::new()).text;
        for kept in [
            "chibi, (red eyes, rain:1.3), snow",
            "(saber (fate), rain:1.2), snow",
            "((red eyes, rain), snow:1.1)",
            "(smile, :), rain:1.2), snow",
        ] {
            assert_eq!(positive(kept), kept);
        }
        // What leaves a group leaves the brackets and the weight with the rest.
        assert_eq!(positive("chibi, (chibi, rain:1.3)"), "chibi, (rain:1.3)");
        assert_eq!(positive("(rain, chibi:1.3), chibi"), "(rain, chibi:1.3)");
        assert_eq!(positive("rain, chibi, (rain, chibi:1.3)"), "rain, chibi");
        assert_eq!(positive("(nobody (fate), rain:1.2)"), "(rain:1.2)");

        let negative = |text: &str| clean_negative(text, &["rain"], None, &[]).text;
        assert_eq!(negative("blurry, (rain, text:1.2)"), "blurry, (text:1.2)");
        assert_eq!(negative("(blurry, text:1.2), text"), "(blurry, text:1.2)");
        let (text, dropped) = cap_extras("(blurry, text, logo:1.2)", "blurry", 1);
        assert_eq!(text, "(blurry, text:1.2)");
        assert_eq!(dropped, ["logo"]);
    }

    #[test]
    fn faces_are_tags_of_their_own() {
        let faces = "1girl, >_<, :), :(, ;), :d, (:3), (o_o:1.2), ^_^";
        let out = clean_positive(faces, Some(&|_: &str| false), &[], &HashSet::new());
        assert_eq!(out.text, faces);
        let twice = clean_positive("(>_<:1.2), >_<, :), :)", None, &[], &HashSet::new());
        assert_eq!(twice.text, "(>_<:1.2), :)");
        assert_eq!(clean_negative(":(, :)", &[], None, &[]).text, ":(, :)");
        assert_eq!(
            clean_positive("rain, (), ((", None, &[], &HashSet::new()).text,
            "rain"
        );
        let (text, changed) = space_underscores("(o_o:1.2), >_<, (@_@:1.1), red_eyes", &[]);
        assert_eq!(text, "(o_o:1.2), >_<, (@_@:1.1), red eyes");
        assert_eq!(changed, 1);
    }

    #[test]
    fn a_lora_keeps_its_file_name() {
        let lora = "1girl, <lora:my_style_(v2):0.8>, red_eyes";
        let (text, changed) = space_underscores(lora, &[]);
        assert_eq!(text, "1girl, <lora:my_style_(v2):0.8>, red eyes");
        assert_eq!(changed, 1);
        let out = clean_positive(&text, Some(&|_: &str| false), &[], &HashSet::new());
        assert_eq!(out.text, text);
        assert_eq!(escape_literal_parens(&text), (text, vec![]));
    }

    #[test]
    fn literal_parens_escaped_weights_kept() {
        let (text, escaped) = escape_literal_parens(
            "makima (chainsaw man), (chibi:2), (glitch:1.5), 2b (nier:automata), already \\(done\\)",
        );
        assert_eq!(
            text,
            "makima \\(chainsaw man\\), (chibi:2), (glitch:1.5), 2b \\(nier:automata\\), already \\(done\\)"
        );
        assert_eq!(escaped, ["(chainsaw man)", "(nier:automata)"]);
        let (nested, _) = escape_literal_parens("(makima \\(chainsaw man\\):2)");
        assert_eq!(nested, "(makima \\(chainsaw man\\):2)");
    }

    #[test]
    fn underscores_spaced_except_faces_scores_and_typed_tags() {
        let (text, changed) = space_underscores(
            "best_quality, cat_ears, sousou no_frieren, o_o, ^_^, score_7_up, my_tag, makima_(chainsaw_man)",
            &["my_tag"],
        );
        assert_eq!(
            text,
            "best quality, cat ears, sousou no frieren, o_o, ^_^, score_7_up, my_tag, makima (chainsaw man)"
        );
        assert_eq!(changed, 4);
        // Prompt variables keep their underscores; the tag beside them is still respelled.
        let (text, changed) = space_underscores(
            "$Species_Kemonomimi, ${Character_Eyes} cat_ears, $$5_off, $Character___Face",
            &[],
        );
        assert_eq!(
            text,
            "$Species_Kemonomimi, ${Character_Eyes} cat ears, $$5 off, $Character___Face"
        );
        assert_eq!(changed, 2);
    }

    #[test]
    fn leaked_aspect_is_found_after_a_letter_that_grows_in_lower_case() {
        let (text, _) = strip_aspect("A street in \u{130}stanbul (16:9)", "16:9 Wide", &[]);
        assert_eq!(text, "A street in \u{130}stanbul");
    }

    #[test]
    fn leaked_aspect_removed_from_tags_and_prose() {
        let (text, removed) = strip_aspect("1girl, rain, night, 2:3_portrait", "2:3 Portrait", &[]);
        assert_eq!(text, "1girl, rain, night");
        assert_eq!(removed, ["2:3_portrait"]);
        let (text, _) = strip_aspect("1girl, tall, 9_16, rain", "9:16 Tall", &[]);
        assert_eq!(text, "1girl, rain");
        let (text, _) = strip_aspect("1girl, portrait, rain", "2:3 Portrait", &[]);
        assert_eq!(text, "1girl, portrait, rain");
        let (text, _) = strip_aspect(
            "A girl stands in the rain (2:3 portrait).",
            "2:3 Portrait",
            &[],
        );
        assert_eq!(text, "A girl stands in the rain.");
        let (text, removed) = strip_aspect("1girl, 16:9", "16:9 Wide", &["a 16:9 television"]);
        assert_eq!(text, "1girl, 16:9");
        assert!(removed.is_empty());
    }
}
