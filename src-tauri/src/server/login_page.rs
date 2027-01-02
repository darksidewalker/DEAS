//! The pages shown before the interface is loaded, in the language the browser asks for.
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use std::{collections::BTreeMap, sync::LazyLock};

type Texts = BTreeMap<String, BTreeMap<String, String>>;
static TEXTS: LazyLock<Texts> = LazyLock::new(|| {
    serde_json::from_str(include_str!("login_texts.json")).expect("bundled login texts")
});

/// The first language of `Accept-Language` DEAS has; browsers send them in the order of preference.
fn language(headers: &HeaderMap) -> &'static str {
    let asked = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let primary = |tag: &str| {
        tag.split('-')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    asked
        .split(',')
        .map(|entry| primary(entry.split(';').next().unwrap_or_default().trim()))
        .find_map(|wanted| TEXTS.keys().find(|name| primary(name) == wanted))
        .map_or("en", String::as_str)
}
/// The texts are part of the program, never input, so they need no escaping.
fn text(language: &str, key: &str) -> &'static str {
    &TEXTS[language][key]
}

fn page(status: StatusCode, language: &str, content: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        format!(
            "<!doctype html><html lang=\"{language}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>DEAS</title><link rel=\"stylesheet\" href=\"/login.css\"><main><h1>DEAS</h1>{content}</main></html>"
        ),
    )
        .into_response()
}

/// What the login form says above the field.
pub(super) enum Message {
    None,
    Missing,
    Wrong,
    Wait(u64),
    Failed,
}
pub(super) fn form(status: StatusCode, headers: &HeaderMap, message: Message) -> Response {
    let language = language(headers);
    let message = match message {
        Message::None => String::new(),
        Message::Missing => text(language, "missing").into(),
        Message::Wrong => text(language, "wrong").into(),
        Message::Wait(seconds) => text(language, "wait").replace("{seconds}", &seconds.to_string()),
        Message::Failed => text(language, "failed").into(),
    };
    let (password, log_in) = (text(language, "password"), text(language, "logIn"));
    page(
        status,
        language,
        &format!(
            "<p role=\"status\">{message}</p><form method=\"post\" action=\"/login\"><label for=\"password\">{password}</label><input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required autofocus><button>{log_in}</button></form>"
        ),
    )
}
pub(super) fn without_interface(headers: &HeaderMap) -> Response {
    let language = language(headers);
    let content = format!("<p>{}</p>", text(language, "noInterface"));
    page(StatusCode::OK, language, &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browsers_first_known_language_is_used() {
        let chosen = |asked: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_LANGUAGE, asked.parse().unwrap());
            language(&headers)
        };
        assert_eq!(chosen("de-AT,de;q=0.9,en;q=0.8"), "de");
        assert_eq!(chosen("ko"), "ko-KR");
        assert_eq!(chosen("nl, zh-Hant;q=0.5"), "zh");
        for other in ["nl", "", "*", "<script>"] {
            assert_eq!(chosen(other), "en", "{other}");
        }
        assert_eq!(language(&HeaderMap::new()), "en");
    }

    #[test]
    fn every_language_has_every_text_and_none_contains_markup() {
        for (name, texts) in TEXTS.iter() {
            assert!(texts.keys().eq(TEXTS["en"].keys()), "{name}");
            assert!(texts["wait"].contains("{seconds}"), "{name}");
            assert!(
                texts.values().all(|t| !t.contains(['<', '>', '&', '"'])),
                "{name}"
            );
        }
    }
}
