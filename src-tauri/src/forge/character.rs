//! Which characters a brief names, decided against the local tag database.
//! Ported from PromptForge server/character.mjs. The rule the whole file is
//! built on: a character tag's NAME PART must equal a run of the brief, and
//! any doubt is an abstention, never a guess — a wrong character puts somebody
//! else's hair colour in the prompt, which is the bug this exists to stop.

use super::tags::{name_part, TagStore};

const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "and",
    "as",
    "at",
    "but",
    "by",
    "for",
    "from",
    "in",
    "into",
    "of",
    "on",
    "or",
    "the",
    "to",
    "with",
    "her",
    "his",
    "its",
    "their",
    "he",
    "she",
    "they",
    "it",
    "is",
    "are",
    "was",
    "were",
    "be",
    "being",
    "been",
    "that",
    "this",
    "these",
    "those",
    "not",
    "no",
    "up",
    "down",
    "out",
    "over",
    "under",
    "while",
    "during",
    "after",
    "before",
    "about",
    "against",
    "between",
    "wearing",
    "standing",
    "sitting",
    "holding",
    "looking",
    "style",
    "art",
    "anime",
    "girl",
    "boy",
    "man",
    "woman",
    "character",
    "scene",
    "shot",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
];
const DESCRIPTION_WORDS: &[&str] = &[
    "dawn", "misty", "mist", "sunny", "hare", "reed", "thunder", "thistle", "scholar", "velvet",
    "knight",
];
const DESCRIPTION_RATIO: i64 = 3;
const APPEARANCE_NOUNS: &[&str] = &[
    "hair", "eye", "eyes", "skin", "fur", "wings", "wing", "tail", "ears", "ear", "horns", "horn",
    "pupils", "irises", "nails", "lips", "scales", "feathers",
];
/// "A silver-haired girl" normalises to "silver haired girl"; without these
/// `silver` resolved silver_(pokemon) and the girl came back with his red hair
/// and grey eyes.
const JOINED_NOUNS: &[&str] = &[
    "haired",
    "eyed",
    "skinned",
    "furred",
    "winged",
    "tailed",
    "eared",
    "horned",
    "scaled",
    "feathered",
    "lipped",
];
/// Words that shade the colour after them: "silver blonde-haired". Any other
/// word there may be a name: "Ganyu blue-haired archer".
const SHADES: &[&str] = &[
    "silver",
    "platinum",
    "gold",
    "golden",
    "ash",
    "strawberry",
    "dark",
    "light",
    "pale",
];
const JOINING_WORDS: &[&str] = &["a", "an", "the", "of", "no", "and", "de", "in", "on", "to"];
const ORDINARY_TOKEN_POSTS: i64 = 1000;
const DOMINANCE: i64 = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub tag: String,
    /// The character's usual tag, when `tag` is a form the brief asked for.
    pub usual: Option<String>,
    pub name: String,
    pub via: &'static str,
    pub post_count: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ambiguous {
    pub name: String,
    pub candidates: Vec<String>,
}

pub struct Options {
    pub min_post_count: i64,
    pub min_solo_post_count: i64,
    pub max_characters: usize,
}

impl Default for Options {
    /// PromptForge's live settings (config/server.yaml `characters`).
    fn default() -> Self {
        Self {
            min_post_count: 50,
            min_solo_post_count: 250,
            max_characters: 3,
        }
    }
}

/// Everything inside the final `_(...)`, or None.
pub fn franchise_part(tag: &str) -> Option<&str> {
    let inner = tag.strip_suffix(')')?;
    let open = inner.rfind("_(")?;
    let fr = &inner[open + 2..];
    (!fr.is_empty() && !fr.contains(['(', ')'])).then_some(fr)
}

/// Lowercase, underscores as spaces, anything but `a-z0-9:'` as a space.
fn normalise(text: &str) -> String {
    let mapped: String = text
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == ':' || c == '\'' || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Contiguous 1..3 word runs, longest first.
pub fn ngrams(text: &str) -> Vec<String> {
    let norm = normalise(text);
    let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
    let mut out: Vec<String> = vec![];
    for n in (1..=3).rev() {
        for run in words.windows(n) {
            if n == 1 {
                let w = run[0];
                if STOPWORDS.contains(&w)
                    || (w.len() < 3 && !w.chars().any(|c| c.is_ascii_digit()))
                    || w.len() < 2
                {
                    continue;
                }
            }
            let gram = run.join(" ");
            if !out.contains(&gram) {
                out.push(gram);
            }
        }
    }
    out
}

/// Whole words only.
fn has_phrase(norm: &str, phrase: &str) -> bool {
    !phrase.is_empty() && format!(" {norm} ").contains(&format!(" {phrase} "))
}

fn has_word(norm: &str, word: &str) -> bool {
    norm.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == word)
}

fn without_own_name(tag: &str, norm: &str) -> String {
    let own = normalise(name_part(tag));
    if own.is_empty() {
        return norm.to_string();
    }
    let padded = format!(" {norm} ");
    padded
        .replacen(&format!(" {own} "), " ", 1)
        .trim()
        .to_string()
}

fn franchise_tokens(tag: &str) -> Vec<String> {
    let own = normalise(name_part(tag));
    normalise(franchise_part(tag).unwrap_or(""))
        .split([' ', ':'])
        .filter(|t| t.len() >= 4 && *t != own)
        .map(String::from)
        .collect()
}

pub fn franchise_mentioned(tag: &str, norm: &str, store: Option<&TagStore>, posts: i64) -> bool {
    let Some(fr) = franchise_part(tag) else {
        return false;
    };
    let whole = normalise(fr);
    if has_phrase(&without_own_name(tag, norm), &whole) {
        return true;
    }
    franchise_tokens(tag)
        .iter()
        .filter(|t| {
            store.is_none_or(|s| !(is_common_word(t, s, posts) || is_descriptive_word(t, s, posts)))
        })
        .any(|t| has_word(norm, t))
}

/// An ordinary noun: an exact general tag at least as busy as the character.
pub fn is_common_word(name: &str, store: &TagStore, character_posts: i64) -> bool {
    let general = store
        .exact_rows(name)
        .iter()
        .find(|(c, _)| *c == 0)
        .map_or(0, |(_, p)| *p);
    general > 0 && general >= character_posts
}

/// A description: a word inside general tags far busier than the character.
pub fn is_descriptive_word(name: &str, store: &TagStore, character_posts: i64) -> bool {
    if character_posts == 0 || name.contains('_') {
        return false;
    }
    if DESCRIPTION_WORDS.contains(&name.to_lowercase().as_str()) {
        return true;
    }
    store.general_token_top(name) >= DESCRIPTION_RATIO * character_posts
}

/// `platinum` in "platinum blonde hair" is a colour, not Platinum.
pub fn is_appearance_modifier(name: &str, brief: &str) -> bool {
    let word = name.to_lowercase();
    if word.contains(['_', ' ']) {
        return false;
    }
    // "a silver-haired boy, Silver from Pokemon" is a look and a name.
    if has_phrase(&normalise(brief), &format!("{word} from")) {
        return false;
    }
    for field in brief.split([',', ';', '\n']) {
        let norm = normalise(field);
        let words: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
        let Some(at) = words.iter().position(|w| *w == word) else {
            continue;
        };
        if at + 1 >= words.len() {
            continue;
        }
        if APPEARANCE_NOUNS.contains(&words[at + 1])
            || words
                .get(at + 2)
                .is_some_and(|w| APPEARANCE_NOUNS.contains(w))
            || JOINED_NOUNS.contains(&words[at + 1])
            || (SHADES.contains(&word.as_str())
                && words.get(at + 2).is_some_and(|w| JOINED_NOUNS.contains(w)))
        {
            return true;
        }
    }
    false
}

fn tokens(raw: &str) -> Vec<&str> {
    raw.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|t| !t.is_empty())
        .collect()
}

fn capitalised(t: &str) -> bool {
    t.chars()
        .next()
        .is_some_and(|c| c.to_lowercase().next() != Some(c))
}

/// Capitalised somewhere, or alone in its comma field.
pub fn written_as_name(name: &str, brief: &str) -> bool {
    let word = name.to_lowercase();
    tokens(brief)
        .iter()
        .any(|t| t.to_lowercase() == word && capitalised(t))
        || brief.split([',', ';', '\n']).any(|f| normalise(f) == word)
}

/// Every word capitalised (joining words exempt), or alone in its field.
pub fn phrase_written_as_name(gram: &str, brief: &str) -> bool {
    let words: Vec<String> = gram
        .to_lowercase()
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    let toks = tokens(brief);
    for run in toks.windows(words.len().max(1)) {
        if !run.iter().zip(&words).all(|(t, w)| t.to_lowercase() == *w) {
            continue;
        }
        if run
            .iter()
            .zip(&words)
            .all(|(t, w)| JOINING_WORDS.contains(&w.as_str()) || capitalised(t))
        {
            return true;
        }
    }
    brief
        .split([',', ';', '\n'])
        .any(|f| normalise(f) == words.join(" "))
}

/// A name made only of ordinary vocabulary ("red fox", "iron man").
pub fn ordinary_phrase(key: &str, store: &TagStore) -> bool {
    let words: Vec<&str> = key
        .split('_')
        .filter(|w| !w.is_empty() && !JOINING_WORDS.contains(w))
        .collect();
    words.len() >= 2
        && words
            .iter()
            .all(|w| store.general_token_top(w) >= ORDINARY_TOKEN_POSTS)
}

/// Quoted speech is not who is in the picture.
pub fn without_dialogue(brief: &str) -> String {
    let mut out = String::with_capacity(brief.len());
    let mut chars = brief.chars().peekable();
    while let Some(c) = chars.next() {
        let close = match c {
            '"' => Some('"'),
            '\u{201c}' => Some('\u{201d}'),
            '\u{300c}' => Some('\u{300d}'),
            _ => None,
        };
        if let Some(close) = close {
            let rest: String = chars.clone().collect();
            if let Some(end) = rest.find([close, '\n']) {
                if rest[end..].starts_with(close) {
                    out.push_str(", ");
                    for _ in 0..rest[..end].chars().count() + 1 {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

pub fn needs_capital(name: &str, store: &TagStore) -> bool {
    if name.contains('_') || name.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    name.chars().count() < 4
        || store
            .exact_rows(name)
            .iter()
            .any(|(c, p)| *c == 0 && *p > 0)
}

/// "Fern FROM Frieren": the series, not a second subject.
pub fn is_franchise_reference(name: &str, norm: &str, store: &TagStore) -> bool {
    let words: Vec<&str> = norm.split(' ').collect();
    let named = name.replace('_', " ");
    let n = named.split(' ').count();
    if words
        .windows(n + 1)
        .any(|w| w[0] == "from" && w[1..].join(" ") == named)
    {
        return true;
    }
    store
        .exact_rows(name)
        .iter()
        .any(|(c, p)| *c == 3 && *p > 0)
}

type Candidate = (String, i64);

pub fn names_anothers_series(
    gram: &str,
    candidates: &[Candidate],
    grams: &[String],
    candidates_of: &mut dyn FnMut(&str) -> Vec<Candidate>,
) -> bool {
    if !candidates.iter().all(|(t, _)| franchise_part(t).is_some()) {
        return false;
    }
    let own: Vec<String> = candidates
        .iter()
        .map(|(t, _)| normalise(franchise_part(t).unwrap_or("")))
        .collect();
    for other in grams {
        if other == gram || other.contains(gram) || gram.contains(other.as_str()) {
            continue;
        }
        for (tag, _) in candidates_of(other) {
            let fr = normalise(franchise_part(&tag).unwrap_or(""));
            if fr.is_empty() || own.contains(&fr) {
                continue;
            }
            if fr == gram || fr.split([' ', ':']).any(|t| t == gram) {
                return true;
            }
        }
    }
    false
}

/// One person in three outfits is one candidate: same name and franchise (or
/// a bare tag owning the name) collapse to the plainest, busiest member.
pub fn collapse_variants(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let bare: Vec<String> = candidates
        .iter()
        .filter(|(t, _)| !t.contains("_("))
        .map(|(t, _)| t.clone())
        .collect();
    let mut groups: Vec<(String, Vec<Candidate>)> = vec![];
    for c in candidates {
        let name = name_part(&c.0).to_string();
        let key = if bare.contains(&name) {
            name
        } else {
            format!("{name}|{}", franchise_part(&c.0).unwrap_or(""))
        };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(c),
            None => groups.push((key, vec![c])),
        }
    }
    let depth = |t: &str| t.matches("_(").count();
    groups
        .into_iter()
        .map(|(_, mut list)| {
            list.sort_by(|a, b| depth(&a.0).cmp(&depth(&b.0)).then(b.1.cmp(&a.1)));
            list.swap_remove(0)
        })
        .collect()
}
/// Words that make the word before them a form: "spirit form", "casual clothes".
const FORM_WORDS: &[&str] = &[
    "form", "version", "ver", "variant", "mode", "look", "outfit", "costume", "clothes",
    "clothing", "attire",
];
/// Last words of qualifiers that are themselves something worn, so "in her
/// swimsuit" and "in her 1st costume" name them without a form word.
const WORN_WORDS: &[&str] = &[
    "costume",
    "outfit",
    "uniform",
    "swimsuit",
    "swimwear",
    "bikini",
    "dress",
    "pajamas",
    "loungewear",
    "streetwear",
    "wear",
    "yukata",
    "kimono",
    "qipao",
    "hoodie",
    "suit",
];
/// Qualifiers that describe the person: "young Joseph Joestar" asks for one
/// with no form word, "Joseph Joestar and an old man" does not.
const PERSON_WORDS: &[&str] = &[
    "young", "old", "adult", "child", "teenage", "teenager", "female", "male",
];

/// Whether the brief asks for this variant of a character. The qualifier
/// appearing somewhere is not enough: hundreds of variants are called `cat`,
/// `dog`, `winter` or `street`, and "Komeiji Koishi petting a cat" would turn
/// her into one. It counts when it is
/// - followed by a form word ("in her spirit form"),
/// - something worn, after "in" or "wearing" ("in a swimsuit", "in a sailor
///   uniform") or alone in its field ("Hina, swimsuit"),
/// - two words or more straight after the name or after "as" ("Raiden Mei as
///   Herrscher of Thunder"),
/// - an age or gender directly before the name, or alone in the field after it
///   ("young Joseph Joestar", "Joseph Joestar, young"), or
/// - typed as the tag itself (`tokisaki_kurumi_(spirit)`).
///
/// The first three must follow the character's name, or stand directly before
/// it, so a form asked of one character does not reach one named later. The
/// series is on every member and names no form; under a bare tag
/// (`by_bare`) the last group is a form like any other.
fn names_form(brief: &str, tag: &str, by_bare: bool) -> bool {
    let mut quals = qualifiers(tag);
    if !by_bare {
        quals.pop();
    }
    if quals.is_empty() {
        return false;
    }
    let plain = |s: &str| s.to_lowercase().replace('\\', "").replace('_', " ");
    let typed = plain(brief);
    // Fields kept apart, so a cue never spans a comma.
    let fields: Vec<String> = brief
        .split([',', ';', '.', '\n'])
        .map(normalise)
        .filter(|f| !f.is_empty())
        .collect();
    let text = fields.join(" | ");
    let words: Vec<&str> = text.split(' ').collect();
    let own = normalise(name_part(tag));
    // The name's longest word stands for it: aliases may turn the order round.
    let anchor = own.split(' ').max_by_key(|w| w.len()).unwrap_or("");
    let bound = |start: usize, end: usize| {
        let next = words[end..].iter().position(|w| *w != "|");
        words[..start].contains(&anchor)
            || next.is_some_and(|n| {
                words[end + n..]
                    .iter()
                    .take(own.split(' ').count())
                    .any(|w| *w == anchor)
            })
    };
    quals.iter().any(|q| {
        let upto = tag.find(&format!("_({q})")).unwrap_or(0) + q.len() + 3;
        if typed.contains(&plain(&tag[..upto])) {
            return true;
        }
        let q = normalise(q);
        let q: Vec<&str> = q.split(' ').filter(|w| !w.is_empty()).collect();
        let Some(last) = q.last() else { return false };
        let worn = WORN_WORDS.contains(last);
        (0..words.len()).any(|at| {
            let mut end = at + q.len();
            if words.get(at..end) != Some(q.as_slice()) {
                return false;
            }
            if q.len() == 1 && PERSON_WORDS.contains(last) {
                let own_len = own.split(' ').count();
                let named = words[end..].iter().take(own_len).copied();
                if named.eq(own.split(' ')) {
                    return true;
                }
                let alone =
                    at > 0 && words[at - 1] == "|" && matches!(words.get(end), None | Some(&"|"));
                let mut fields = words[..at.saturating_sub(1)].rsplit(|w| *w == "|");
                if alone && fields.next().is_some_and(|f| f.contains(&anchor)) {
                    return true;
                }
            }
            let form = words.get(end).is_some_and(|w| FORM_WORDS.contains(w));
            let before = match words[..at] {
                [.., prep, "a" | "an" | "the" | "her" | "his" | "their" | "its"] => prep,
                [.., prep] => prep,
                [] => "",
            };
            let next = words.get(end).copied().unwrap_or("|");
            // "Dan Heng Imbibitor Lunae", "Raiden Mei as Herrscher of Thunder".
            if q.len() > 1
                && (before == "as" || own.split(' ').next_back() == Some(before))
                && words[..at].contains(&anchor)
            {
                return true;
            }
            let worded = ["in", "wearing", "wears"].contains(&before);
            // "in a sailor uniform": the form, then what kind of garment it is.
            let garment = worded && WORN_WORDS.contains(&next);
            let field = worn && at > 0 && words[at - 1] == "|" && next == "|";
            if form || garment {
                end += 1;
            }
            (form || garment || field || (worn && worded)) && bound(at, end)
        })
    })
}

/// Every `_(...)` group in a tag, outermost-last: `zhongli_(archon)_(genshin_impact)`
/// gives `archon`, `genshin_impact`.
fn qualifiers(tag: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = tag;
    while let Some(open) = rest.find("_(") {
        let inner = &rest[open + 2..];
        let Some(close) = inner.find(')') else { break };
        let q = &inner[..close];
        if !q.is_empty() && !q.contains('(') {
            out.push(q);
        }
        rest = &inner[close + 1..];
    }
    out
}

/// The form of `tag` the brief asks for, if any: "Kurumi in her spirit form"
/// is `tokisaki_kurumi_(spirit)`. Looked up only once it is settled who is
/// meant, so asking for a form never changes or loses the character.
fn form_asked_for(tag: &str, store: &TagStore, min_posts: i64, brief: &str) -> Option<String> {
    let own = name_part(tag);
    let named: Vec<Candidate> = store
        .characters_named(own)
        .into_iter()
        .filter(|(_, posts)| *posts >= min_posts)
        .collect();
    // As in collapse_variants: a bare tag owns every variant of its name,
    // otherwise only those of the same series are the same person.
    let by_bare = named.iter().any(|(t, _)| t == own);
    named
        .into_iter()
        .filter(|(t, _)| {
            name_part(t) == own
                && (by_bare || franchise_part(t) == franchise_part(tag))
                && names_form(brief, t, by_bare)
        })
        .max_by_key(|(_, posts)| *posts)
        .map(|(t, _)| t)
}

pub fn disambiguate_by_franchise(candidates: &[Candidate], norm: &str) -> Option<Candidate> {
    let whole: Vec<&Candidate> = candidates
        .iter()
        .filter(|(t, _)| {
            franchise_part(t)
                .is_some_and(|fr| has_phrase(&without_own_name(t, norm), &normalise(fr)))
        })
        .collect();
    if whole.len() == 1 {
        return Some(whole[0].clone());
    }
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    for (t, _) in candidates {
        let mut seen = franchise_tokens(t);
        seen.sort();
        seen.dedup();
        for tok in seen {
            *counts.entry(tok).or_default() += 1;
        }
    }
    let unique: Vec<&Candidate> = candidates
        .iter()
        .filter(|(t, _)| {
            franchise_tokens(t)
                .iter()
                .any(|tok| counts.get(tok) == Some(&1) && has_word(norm, tok))
        })
        .collect();
    (unique.len() == 1).then(|| unique[0].clone())
}

pub fn dominant_candidate(candidates: &[Candidate]) -> Option<Candidate> {
    if candidates.len() < 2 {
        return None;
    }
    let mut sorted = candidates.to_vec();
    sorted.sort_by_key(|c| std::cmp::Reverse(c.1));
    (sorted[0].1 >= DOMINANCE * sorted[1].1).then(|| sorted[0].clone())
}

/// A two- or three-word run that is a character's full name through an alias.
pub fn full_name_of(gram: &str, store: &TagStore, min_posts: i64) -> Option<Candidate> {
    let words: Vec<&str> = gram.split(' ').collect();
    if !(2..=3).contains(&words.len()) {
        return None;
    }
    let mut orders = vec![words.clone()];
    if words.len() == 2 {
        orders.push(vec![words[1], words[0]]);
    }
    for order in orders {
        let Some(target) = store.alias_target(&order.join("_")) else {
            continue;
        };
        if !name_part(&target).split('_').all(|w| order.contains(&w)) {
            continue;
        }
        if let Some(row) = store
            .characters_named(name_part(&target))
            .into_iter()
            .find(|(t, _)| *t == target)
        {
            if row.1 >= min_posts {
                return Some(row);
            }
        }
    }
    None
}

pub fn resolve(brief: &str, store: &TagStore, opts: &Options) -> (Vec<Resolved>, Vec<Ambiguous>) {
    let (mut resolved, mut ambiguous) = (vec![], vec![]);
    if brief.trim().is_empty() {
        return (resolved, ambiguous);
    }
    let brief = without_dialogue(brief);
    let norm = normalise(&brief);
    let grams = ngrams(&brief);
    let mut claimed: Vec<String> = vec![];
    let mut cache: std::collections::HashMap<String, Vec<Candidate>> = Default::default();
    let mut candidates_of = |gram: &str| -> Vec<Candidate> {
        cache
            .entry(gram.to_string())
            .or_insert_with(|| {
                collapse_variants(
                    store
                        .characters_named(&gram.replace(' ', "_"))
                        .into_iter()
                        .filter(|(_, p)| *p >= opts.min_post_count)
                        .collect(),
                )
            })
            .clone()
    };

    let settle = |(tag, post_count): Candidate, name: &str, via| {
        let form = form_asked_for(&tag, store, opts.min_post_count, &brief).filter(|f| *f != tag);
        let (tag, usual) = match form {
            Some(form) => (form, Some(tag)),
            None => (tag, None),
        };
        Resolved {
            tag,
            usual,
            name: name.to_string(),
            via,
            post_count,
        }
    };
    for gram in &grams {
        if resolved.len() >= opts.max_characters {
            break;
        }
        if claimed
            .iter()
            .any(|c| c.contains(gram.as_str()) || gram.contains(c.as_str()))
        {
            continue;
        }
        let key = gram.replace(' ', "_");

        if let Some(full) = full_name_of(gram, store, opts.min_post_count) {
            if ordinary_phrase(&key, store)
                && !phrase_written_as_name(gram, &brief)
                && !franchise_mentioned(&full.0, &norm, Some(store), full.1)
            {
                continue;
            }
            resolved.push(settle(full, gram, "full name"));
            claimed.push(gram.clone());
            continue;
        }

        let candidates = candidates_of(gram);
        if candidates.is_empty() {
            continue;
        }
        if is_franchise_reference(&key, &norm, store) {
            continue;
        }
        if names_anothers_series(gram, &candidates, &grams, &mut candidates_of) {
            continue;
        }
        let best_posts = candidates.iter().map(|(_, p)| *p).max().unwrap_or(0);
        let series_named = candidates
            .iter()
            .any(|(t, p)| franchise_mentioned(t, &norm, Some(store), *p));
        if is_appearance_modifier(&key, &brief) {
            continue;
        }
        if !series_named {
            let bare = ["a_", "an_", "the_"]
                .iter()
                .find_map(|a| key.strip_prefix(a))
                .unwrap_or(&key);
            let guard_key = if bare != key && !bare.contains('_') {
                bare
            } else {
                key.as_str()
            };
            let guard_gram = guard_key.replace('_', " ");
            if needs_capital(guard_key, store) && !written_as_name(&guard_gram, &brief) {
                continue;
            }
            if ordinary_phrase(guard_key, store) && !phrase_written_as_name(&guard_gram, &brief) {
                continue;
            }
            if is_common_word(guard_key, store, best_posts)
                || is_descriptive_word(guard_key, store, best_posts)
            {
                continue;
            }
            if !guard_key.contains('_') && best_posts < opts.min_solo_post_count {
                continue;
            }
        }
        let picked = if candidates.len() == 1 {
            Some((candidates[0].clone(), "unique name"))
        } else if let Some(c) = disambiguate_by_franchise(&candidates, &norm) {
            Some((c, "franchise named in brief"))
        } else {
            dominant_candidate(&candidates).map(|c| (c, "far the best known of that name"))
        };
        match picked {
            Some((who, via)) => resolved.push(settle(who, gram, via)),
            None => ambiguous.push(Ambiguous {
                name: gram.clone(),
                candidates: candidates.iter().take(5).map(|(t, _)| t.clone()).collect(),
            }),
        }
        claimed.push(gram.clone());
    }
    (resolved, ambiguous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::tags::tests::fixture;

    fn tags_of(brief: &str) -> Vec<String> {
        let store = fixture();
        resolve(brief, &store, &Options::default())
            .0
            .into_iter()
            .map(|r| r.tag)
            .collect()
    }

    #[test]
    fn named_characters_resolve() {
        assert_eq!(
            tags_of("frieren sitting by a campfire, Fern asleep against her shoulder"),
            ["frieren", "fern_(sousou_no_frieren)"]
        );
        assert_eq!(
            tags_of("Makima from Chainsaw Man on a rooftop"),
            ["makima_(chainsaw_man)"]
        );
        assert_eq!(
            tags_of("1girl, fern, long hair"),
            ["fern_(sousou_no_frieren)"]
        );
    }

    #[test]
    fn ordinary_words_never_summon_strangers() {
        assert!(tags_of("a cup of tea on a low table").is_empty());
        assert!(tags_of("a long dusty road").is_empty());
        assert!(tags_of("fern growing in a workshop").is_empty());
        assert!(tags_of("a fairy with platinum blonde hair and red eyes").is_empty());
    }

    #[test]
    fn joined_features_are_modifiers() {
        assert!(is_appearance_modifier(
            "silver",
            "a silver-haired girl reading in a library"
        ));
        assert!(is_appearance_modifier(
            "silver",
            "silver-haired knight resting by a campfire"
        ));
        for p in ["grey-eyed", "scarlet-winged", "ivory-skinned"] {
            let word = p.split('-').next().unwrap();
            assert!(
                is_appearance_modifier(word, &format!("a {p} woman, night")),
                "{p}"
            );
        }
        assert!(is_appearance_modifier(
            "silver",
            "a silver blonde-haired girl"
        ));
        // The Pokemon character named as one still is not a modifier.
        assert!(!is_appearance_modifier(
            "silver",
            "silver from pokemon, red hair"
        ));
        // A name beside somebody's look is still a name.
        for brief in ["Ganyu blue-haired archer", "ganyu (blue-haired) at dusk"] {
            assert!(!is_appearance_modifier("ganyu", brief), "{brief}");
        }
        assert_eq!(tags_of("Frieren white-haired elf reading"), ["frieren"]);
        assert_eq!(
            tags_of("a silver-haired boy, Silver from Pokemon"),
            ["silver_(pokemon)"]
        );
        // End to end: the girl keeps her own hair, and naming the series
        // still brings him.
        assert!(tags_of("a silver-haired girl reading in a library").is_empty());
        assert_eq!(
            tags_of("Silver from Pokemon, red hair"),
            ["silver_(pokemon)"]
        );
    }

    #[test]
    fn shared_names_need_a_reason() {
        // Rem from Re:Zero dwarfs the other Rem tenfold.
        assert_eq!(tags_of("Rem in a maid outfit"), ["rem_(re:zero)"]);
        // Costume variants are one person.
        assert_eq!(
            tags_of("Zhongli at the harbour"),
            ["zhongli_(genshin_impact)"]
        );
    }

    /// Prints one JSON line per brief for comparison with PromptForge's own
    /// resolver: `DEAS_FORGE_DATA=<dir> DEAS_FORGE_BRIEFS=<json> cargo test -- --ignored parity`.
    #[test]
    #[ignore = "needs DEAS_FORGE_DATA and DEAS_FORGE_BRIEFS"]
    fn parity() {
        let dir = std::path::PathBuf::from(std::env::var("DEAS_FORGE_DATA").unwrap());
        let store = TagStore::open(&dir.join("tags.sqlite")).unwrap();
        let briefs: Vec<String> = serde_json::from_str(
            &std::fs::read_to_string(std::env::var("DEAS_FORGE_BRIEFS").unwrap()).unwrap(),
        )
        .unwrap();
        for brief in briefs {
            let (r, a) = resolve(&brief, &store, &Options::default());
            let line = serde_json::json!({
                "brief": brief,
                "resolved": r.iter().map(|x| &x.tag).collect::<Vec<_>>(),
                "ambiguous": a.iter().map(|x| &x.name).collect::<Vec<_>>(),
            });
            println!("PARITY {line}");
        }
    }

    #[test]
    fn a_form_the_brief_asks_for_is_kept() {
        assert_eq!(
            tags_of("Tokisaki Kurumi in her spirit form, smiling"),
            ["tokisaki_kurumi_(spirit)"]
        );
        assert_eq!(tags_of("Tokisaki Kurumi on a rooftop"), ["tokisaki_kurumi"]);
        // Whole words only: "spirited" is not "spirit".
        assert_eq!(tags_of("a spirited tokisaki kurumi"), ["tokisaki_kurumi"]);
        // An inner qualifier picks the outfit, not the series.
        assert_eq!(
            tags_of("Zhongli in his archon form"),
            ["zhongli_(archon)_(genshin_impact)"]
        );
        assert_eq!(
            tags_of("Zhongli from Genshin Impact"),
            ["zhongli_(genshin_impact)"]
        );
        let store = fixture();
        let hit = &resolve("Zhongli in his archon form", &store, &Options::default()).0[0];
        assert_eq!(hit.usual.as_deref(), Some("zhongli_(genshin_impact)"));
    }

    #[test]
    fn asking_for_a_form_never_loses_the_character() {
        // Hina is known by her usual tag's posts; the swimsuit's own 2,423
        // against another Hina's 596 left nobody.
        assert_eq!(tags_of("Hina on the beach"), ["hina_(blue_archive)"]);
        assert_eq!(
            tags_of("Hina in a swimsuit on the beach"),
            ["hina_(swimsuit)_(blue_archive)"]
        );
        // An alias that already means a form keeps it.
        assert_eq!(
            tags_of("Future Trunks on a rooftop"),
            ["trunks_(future)_(dragon_ball)"]
        );
    }

    #[test]
    fn a_word_in_the_scene_is_not_a_form() {
        let has = |tag: &str, by_bare: bool, brief: &str| names_form(brief, tag, by_bare);
        let koishi = "komeiji_koishi_(cat)";
        for brief in [
            "Komeiji Koishi petting a cat",
            "Komeiji Koishi, cat, garden",
            "a cat, outfit of Komeiji Koishi",
        ] {
            assert!(!has(koishi, true, brief), "{brief}");
        }
        for brief in [
            "Komeiji Koishi in her cat form",
            "cat form Komeiji Koishi",
            "komeiji_koishi_(cat), garden",
            r"komeiji koishi \(cat\)",
        ] {
            assert!(has(koishi, true, brief), "{brief}");
        }
        let street = "shirakami_fubuki_(street)";
        assert!(!has(street, true, "Shirakami Fubuki in a street, raining"));
        assert!(!has(
            "shigure_(hot_spring)_(blue_archive)",
            false,
            "Shigure relaxing in a hot spring"
        ));
        // Something worn needs no form word, but does need to be worn.
        let hina = "hina_(swimsuit)_(blue_archive)";
        assert!(has(hina, false, "Hina in a swimsuit, blue archive"));
        assert!(has(hina, false, "Hina wearing her swimsuit"));
        assert!(!has(hina, false, "Hina buying a swimsuit"));
        assert!(has(hina, false, "Hina (blue archive), swimsuit, beach"));
        let toki = "toki_(bunny)_(blue_archive)";
        assert!(has(toki, false, "Toki in bunny suit, blue archive"));
        assert!(!has(toki, false, "Toki holding a bunny, blue archive"));
        // Two words or more straight after the name, or after "as".
        for (tag, brief) in [
            ("dan_heng_(imbibitor_lunae)", "Dan Heng Imbibitor Lunae"),
            (
                "raiden_mei_(herrscher_of_thunder)",
                "Raiden Mei as Herrscher of Thunder",
            ),
            (
                "usada_pekora_(1st_costume)",
                "usada pekora, 1st costume, smile",
            ),
        ] {
            assert!(has(tag, true, brief), "{brief}");
        }
        assert!(!has(
            "hatsune_miku_(blue_archive)",
            true,
            "Hina, Hatsune Miku, blue archive"
        ));
        assert!(has(
            "houshou_marine_(1st_costume)",
            true,
            "Houshou Marine in her 1st costume"
        ));
        // An age or gender counts beside the name, not elsewhere in the scene.
        let young = "joseph_joestar_(young)";
        let old = "joseph_joestar_(old)";
        assert!(has(young, true, "a young Joseph Joestar posing"));
        assert!(has(young, true, "Joseph Joestar, young, 1boy"));
        assert!(has(old, true, "Joseph Joestar, old, castle"));
        assert!(!has(old, true, "Joseph Joestar, old castle"));
        assert!(!has(old, true, "Joseph Joestar talking to an old man"));
        assert!(!has(
            young,
            true,
            "Joseph Joestar and a young Caesar Zeppeli"
        ));
        // Another character's series is no form of this one.
        assert!(!has(
            "hatsune_miku_(blue_archive)",
            true,
            "Hatsune Miku with Hina from Blue Archive"
        ));
        // A form belongs to the name before it, not to one that comes later.
        let brief = "Tokisaki Kurumi in her spirit form with Mari from Omori";
        assert!(has("tokisaki_kurumi_(spirit)", true, brief));
        assert!(!has("mari_(spirit)_(omori)", false, brief));
        // End to end.
        assert_eq!(
            tags_of("Tokisaki Kurumi summoning a spirit"),
            ["tokisaki_kurumi"]
        );
    }

    #[test]
    fn dialogue_is_not_a_name() {
        assert_eq!(
            without_dialogue("the crowd shouts \"Encore!\" at her"),
            "the crowd shouts ,  at her"
        );
    }
}
