//! The third pass over one positive prompt — a port of upstream PromptForge's
//! `server/tagpass.mjs` (pinned revision `3786629`, the revision DEAS
//! re-exported the forge pack from).
//!
//! Anima v5 writes the positive prompt as three labelled lines —
//! `Core tags:`, `Text modifiers:` and `Description:` — and upstream's server
//! joins them into the one line Anima takes, tags first and prose last, after
//! checking every core tag against the Danbooru database. DEAS's native engine
//! had no such pass, so from 0.4.20 the labels reached the model verbatim
//! (issue #112).
//!
//! Upstream also offers a lexicon resolver here ("beauty mark" is `mole`), but
//! at the pinned revision no model sets `lexicon: true` in its registry, so
//! upstream itself only verifies and never remaps. DEAS mirrors that: a core
//! tag that is neither real, always-valid, a card pattern nor one of the
//! user's text modifiers is dropped, as upstream drops it. The 13 MB
//! paraphrase file stays unbundled; a resolver, if ever wanted, slots in at
//! `check` below.
//!
//! The one-list shape (no labels) is handed back untouched: upstream's
//! one-list path only ever replaces through the lexicon resolver, which is
//! not bundled, so it is a no-op here too.

use super::clean;
use std::collections::HashSet;

/// The three labelled sections, in the order the writer emits them.
const SECTIONS: [(&str, Section); 3] = [
    ("core tags", Section::Tags),
    ("text modifiers", Section::Modifiers),
    ("description", Section::Description),
];

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Tags,
    Modifiers,
    Description,
}

fn index(section: Section) -> usize {
    match section {
        Section::Tags => 0,
        Section::Modifiers => 1,
        Section::Description => 2,
    }
}

pub struct Labelled {
    pub tags: String,
    pub modifiers: String,
    pub description: String,
}

/// The labelled shape, or `None` when the text carries no label at all.
///
/// Anything before the first label counts as tags — a model that starts
/// straight in with its tags and only labels the later lines has still said
/// which is which. Tolerates the markdown a model sometimes wraps a label in
/// (`**Core tags:**`), case differences and extra whitespace.
pub fn split_labelled(text: &str) -> Option<Labelled> {
    let mut parts: [Vec<&str>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut current = Section::Tags;
    let mut labels = 0;
    for line in text.lines() {
        let rest = match strip_label(line) {
            Some((section, after)) => {
                current = section;
                labels += 1;
                after
            }
            None => line,
        };
        let rest = rest.trim();
        if !rest.is_empty() {
            parts[index(current)].push(rest);
        }
    }
    if labels == 0 {
        return None;
    }
    Some(Labelled {
        tags: parts[0].join(", "),
        modifiers: parts[1].join(", "),
        description: parts[2].join(" "),
    })
}

fn trim_label_chars(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || c == '*' || c == '_')
}

/// Strips one `Core tags:`-shaped label off a line, markdown and case
/// tolerant, returning the section and whatever follows the colon.
fn strip_label(line: &str) -> Option<(Section, &str)> {
    let t = trim_label_chars(line);
    for (name, section) in SECTIONS {
        let Some((start, rest)) = t.split_at_checked(name.len()) else {
            continue;
        };
        if start.eq_ignore_ascii_case(name) {
            let rest = trim_label_chars(rest);
            if let Some(after) = rest.strip_prefix(':') {
                return Some((section, trim_label_chars(after)));
            }
        }
    }
    None
}

/// Comparable form: escapes off, then the lexicon's own normalisation
/// (upstream `keyOf` = `normalizePhrase` over the unescaped tag). Non-ASCII
/// letters survive here where upstream's NFKD would fold them; the keys only
/// ever meet themselves within one pass, so the two agree on every real tag.
fn key_of(s: &str) -> String {
    let unescaped = s.replace("\\(", "(").replace("\\)", ")");
    let mut out = String::with_capacity(unescaped.len());
    let mut space = false;
    for c in unescaped.chars() {
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.extend(c.to_lowercase());
        } else {
            space = true;
        }
    }
    out
}

/// [`key_of`], except for a face: it has one letter or none, so its signs tell it apart.
fn tag_key(tag: &str) -> String {
    let key = key_of(tag);
    if key.chars().count() < 2 {
        return clean::face_key(tag);
    }
    key
}

/// `(chibi:2)` is the tag `chibi` at weight 2; `(:3)` is a face.
fn unweigh(item: &str) -> &str {
    if let Some(body) = item.strip_prefix('(').and_then(|b| b.strip_suffix(')')) {
        if let Some(colon) = body.rfind(':') {
            let number = body[colon + 1..].trim();
            if !body[..colon].trim().is_empty()
                && !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                return body[..colon].trim();
            }
        }
    }
    item
}

/// What the Anima card itself defines and no danbooru table holds: the score
/// ladder and the year tags.
fn card_pattern(bare: &str) -> bool {
    let low = bare.trim().to_lowercase();
    if let Some(rest) = low.strip_prefix("score_") {
        let mut it = rest.chars();
        return it.next().is_some_and(|c| c.is_ascii_digit()) && matches!(it.as_str(), "" | "_up");
    }
    if let Some(rest) = low.strip_prefix("year ") {
        let mut it = rest.chars();
        return (0..4).all(|_| it.next().is_some_and(|c| c.is_ascii_digit()))
            && it.next().is_none();
    }
    false
}

/// A user's text-modifier vocabulary: every backticked term under the
/// `## Text modifiers` heading of the compact visual-direction document. Read
/// from the document rather than copied here, so his edits to it land.
pub fn modifier_vocabulary(markdown: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut in_section = false;
    for line in markdown.lines() {
        let t = line.trim_end();
        if !in_section {
            if t.trim() == "## Text modifiers" {
                in_section = true;
            }
            continue;
        }
        if t.starts_with("## ") || t.starts_with("Example:") {
            break;
        }
        let mut rest = t;
        while let Some(start) = rest.find('`') {
            let after = &rest[start + 1..];
            match after.find('`') {
                Some(end) => {
                    let k = key_of(&after[..end]);
                    if !k.is_empty() {
                        set.insert(k);
                    }
                    rest = &after[end + 1..];
                }
                None => break,
            }
        }
    }
    set
}

pub struct Pass {
    pub text: String,
    pub labelled: bool,
    pub dropped: Vec<String>,
    pub moved: Vec<String>,
}

/// Run the pass over one positive prompt.
///
/// `known` is the tag-database check (`None` means no database, and then
/// nothing is ever removed); `allowed` the always-valid words, the model's
/// quality presets and styles; `spared` what the person typed; `modifiers`
/// their text-modifier vocabulary. Only the labelled shape changes the text.
pub fn tag_pass(
    text: &str,
    known: Option<&dyn Fn(&str) -> bool>,
    allowed: &[String],
    spared: &[&str],
    modifiers: &HashSet<String>,
) -> Pass {
    let Some(labelled) = split_labelled(text) else {
        return Pass {
            text: text.to_string(),
            labelled: false,
            dropped: Vec::new(),
            moved: Vec::new(),
        };
    };
    let allowed_keys: HashSet<String> = allowed.iter().map(|s| tag_key(s)).collect();
    let spared_keys: HashSet<String> = spared
        .iter()
        .flat_map(|s| clean::tags(s))
        .map(|t| tag_key(&t))
        .collect();
    let mut dropped = Vec::new();
    let mut moved = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let is_allowed = |bare: &str| {
        let k = tag_key(bare);
        let bare = bare.trim();
        allowed_keys.contains(&k)
            || spared_keys.contains(&k)
            // Upstream spares its `@` wildcards; DEAS's are `$variables`,
            // which the tag clean-up already treats as names, not tags.
            || bare.starts_with('@')
            || bare.starts_with('$')
            // `<lora:my_style:0.8>` names a file.
            || (bare.starts_with('<') && bare.ends_with('>') && bare.contains(':'))
            || card_pattern(bare)
    };

    // Strict on the tag line: kept if real, moved if it is one of the user's
    // modifiers on the wrong line, dropped if neither. Without a database
    // nothing is ever removed, and a modifier on the tag line stays put.
    let has_db = known.is_some();
    let tags = clean::filter_tags(&labelled.tags, &mut |item| {
        let bare = unweigh(item).replace("\\(", "(").replace("\\)", ")");
        let k = tag_key(&bare);
        if k.is_empty() {
            return false;
        }
        if is_allowed(&bare) || known.is_some_and(|f| f(&bare)) {
            return seen.insert(k);
        }
        if has_db {
            if modifiers.contains(&k) {
                moved.push(item.to_string());
            } else {
                dropped.push(item.to_string());
            }
            return false;
        }
        seen.insert(k)
    });
    // Modifiers as written, after any moved off the tag line. Only one that
    // repeats a tag already on the line goes — a modifier never duplicates a
    // native tag.
    let written = format!("{}, {}", moved.join(", "), labelled.modifiers);
    let mods = clean::filter_tags(&written, &mut |m| {
        let k = tag_key(m);
        !k.is_empty() && seen.insert(k)
    });
    let list = [tags, mods]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let prose = labelled.description.trim();
    let text = match (list.is_empty(), prose.is_empty()) {
        (false, false) => format!("{list}, {prose}"),
        (false, true) => list,
        (true, false) => prose.to_string(),
        (true, true) => String::new(),
    };
    Pass {
        text,
        labelled: true,
        dropped,
        moved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(words: &[&str]) -> HashSet<String> {
        words.iter().map(|w| key_of(w)).collect()
    }

    #[test]
    fn split_takes_the_three_lines_in_order() {
        let l = split_labelled(
            "Core tags: 1girl, solo\nText modifiers: cinematic lighting\nDescription: She walks.",
        )
        .unwrap();
        assert_eq!(l.tags, "1girl, solo");
        assert_eq!(l.modifiers, "cinematic lighting");
        assert_eq!(l.description, "She walks.");
    }

    #[test]
    fn split_reads_lines_with_letters_longer_than_one_byte() {
        // The ninth byte of the line, where "core tags" would end, is inside the apostrophe.
        assert!(split_labelled("The girl\u{2019}s hair is red.").is_none());
        assert!(split_labelled("Eine sch\u{f6}ne Stra\u{df}e \u{2013} nachts").is_none());
    }

    #[test]
    fn split_tolerates_markdown_case_and_whitespace() {
        let l =
            split_labelled("**Core tags:**  1girl\nTEXT MODIFIERS: grain\n  description: prose")
                .unwrap();
        assert_eq!(l.tags, "1girl");
        assert_eq!(l.modifiers, "grain");
        assert_eq!(l.description, "prose");
    }

    #[test]
    fn split_accepts_missing_lines() {
        let l = split_labelled("Core tags: 1girl\nDescription: She walks.").unwrap();
        assert_eq!(l.tags, "1girl");
        assert_eq!(l.modifiers, "");
        assert_eq!(l.description, "She walks.");
    }

    #[test]
    fn split_counts_text_before_the_first_label_as_tags() {
        let l = split_labelled("1girl, solo\nText modifiers: grain").unwrap();
        assert_eq!(l.tags, "1girl, solo");
        assert_eq!(l.modifiers, "grain");
    }

    #[test]
    fn split_joins_a_wrapped_description_with_spaces() {
        let l = split_labelled("Description: one line\nand a second").unwrap();
        assert_eq!(l.description, "one line and a second");
    }

    #[test]
    fn split_returns_none_without_a_label() {
        assert!(split_labelled("1girl, solo, she walks.").is_none());
        assert!(split_labelled("").is_none());
    }

    #[test]
    fn vocabulary_reads_the_backticked_terms_of_the_section() {
        let doc = "intro\n## Text modifiers\n\n`cinematic lighting`, `subtle film grain`\n\n## Other\n\n`not this`\n";
        assert_eq!(
            modifier_vocabulary(doc),
            set(&["cinematic lighting", "subtle film grain"])
        );
    }

    #[test]
    fn vocabulary_stops_at_the_example_paragraph() {
        let doc = "## Text modifiers\n\n`grain`\n\nExample: `native tag, not a modifier`\n";
        assert_eq!(modifier_vocabulary(doc), set(&["grain"]));
    }

    #[test]
    fn pass_joins_and_validates_the_labelled_lines() {
        let known = |t: &str| matches!(t, "1girl" | "solo" | "long hair");
        let out = tag_pass(
            "Core tags: 1girl, solo, long hair, made_up_tag, score_7, year 2024\n\
             Text modifiers: cinematic lighting\n\
             Description: She walks alone.",
            Some(&known),
            &["masterpiece".to_string()],
            &[],
            &set(&["cinematic lighting"]),
        );
        assert!(out.labelled);
        assert_eq!(
            out.text,
            "1girl, solo, long hair, score_7, year 2024, cinematic lighting, She walks alone."
        );
        assert_eq!(out.dropped, vec!["made_up_tag".to_string()]);
    }

    #[test]
    fn pass_keeps_allowed_spared_and_weighted_tags() {
        let known = |t: &str| matches!(t, "1girl" | "chibi");
        let out = tag_pass(
            "Core tags: masterpiece, 1girl, (chibi:2), $wild_card, user_tag\n\
             Description: prose.",
            Some(&known),
            &["masterpiece".to_string()],
            &["user_tag"],
            &HashSet::new(),
        );
        assert_eq!(
            out.text,
            "masterpiece, 1girl, (chibi:2), $wild_card, user_tag, prose."
        );
        assert!(out.dropped.is_empty());
    }

    #[test]
    fn pass_moves_a_modifier_off_the_tag_line() {
        let known = |t: &str| t == "1girl";
        let out = tag_pass(
            "Core tags: 1girl, three-quarter view\nText modifiers: grain\nDescription: prose.",
            Some(&known),
            &[],
            &[],
            &set(&["three-quarter view"]),
        );
        assert_eq!(out.text, "1girl, three-quarter view, grain, prose.");
        assert_eq!(out.moved, vec!["three-quarter view".to_string()]);
    }

    #[test]
    fn pass_deduplicates_across_the_lines() {
        let known = |t: &str| t == "1girl";
        let out = tag_pass(
            "Core tags: 1girl, 1girl\nText modifiers: 1girl, grain\nDescription: prose.",
            Some(&known),
            &[],
            &[],
            &set(&["grain"]),
        );
        assert_eq!(out.text, "1girl, grain, prose.");
    }

    #[test]
    fn pass_hands_an_unlabelled_prompt_back_untouched() {
        let out = tag_pass(
            "1girl, solo, she walks.",
            Some(&|_: &str| false),
            &[],
            &[],
            &HashSet::new(),
        );
        assert!(!out.labelled);
        assert_eq!(out.text, "1girl, solo, she walks.");
        assert!(out.dropped.is_empty());
    }

    #[test]
    fn pass_keeps_weighted_groups_faces_and_loras() {
        let known = |t: &str| matches!(t, "1girl" | "red eyes" | "rain" | ">_<" | ":d");
        let run = |tags: &str| {
            tag_pass(
                &format!("Core tags: {tags}\nText modifiers: grain"),
                Some(&known),
                &[],
                &[],
                &HashSet::new(),
            )
        };
        for kept in [
            "1girl, (red eyes, rain:1.2)",
            "1girl, >_<, :d",
            "1girl, (>_<:1.2)",
            "1girl, <lora:my_style:0.8>",
        ] {
            assert_eq!(run(kept).text, format!("{kept}, grain"));
        }
        let out = run("1girl, (red eyes, madeuptag:1.2), ^_^");
        assert_eq!(out.text, "1girl, (red eyes:1.2), grain");
        assert_eq!(out.dropped, ["madeuptag", "^_^"]);
    }

    #[test]
    fn pass_without_a_database_removes_nothing_but_still_joins() {
        let out = tag_pass(
            "Core tags: 1girl, made_up_tag\nDescription: prose.",
            None,
            &[],
            &[],
            &HashSet::new(),
        );
        assert_eq!(out.text, "1girl, made_up_tag, prose.");
        assert!(out.dropped.is_empty());
    }
}
