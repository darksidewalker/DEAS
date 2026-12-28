//! The interface itself, and the few requests it sends to ComfyUI directly.
use super::http::{problem, Server};
use axum::{
    body::{Body, Bytes},
    extract::{RawQuery, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use deas_headless::Manager;
use futures_util::StreamExt;
use std::{path::PathBuf, time::Duration};

/// As in the desktop window, without its private addresses and without ComfyUI's editor.
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://*.civitai.com; media-src 'self' data: blob: https://image.civitai.com https://images.civitai.com https://blobs-b2.civitai.com; font-src 'self' data:; connect-src 'self' data: blob:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-src 'none'; frame-ancestors 'none'";
const MAX_CHECK: usize = 4 << 20;

/// The built interface: `web` beside the program, or the folder given at the start.
pub fn folder(given: Option<PathBuf>) -> Option<PathBuf> {
    let folder = given.or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("web")))?;
    folder.join("index.html").is_file().then_some(folder)
}

fn kind(path: &str) -> Option<&'static str> {
    Some(match path.rsplit('.').next()? {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "mp3" => "audio/mpeg",
        "wasm" => "application/wasm",
        _ => return None,
    })
}

pub async fn page(State(server): State<Server>, uri: Uri) -> Response {
    let Some(web) = &server.web else {
        return match uri.path() {
            "/" => super::http::without_interface(),
            _ => problem(StatusCode::NOT_FOUND, "notFound"),
        };
    };
    let name = match uri.path() {
        "/" => "index.html",
        path => &path[1..],
    };
    // Built files have plain names; anything else is not one of them.
    let plain = name.split('/').all(|part| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    });
    let Some(kind) = kind(name).filter(|_| plain) else {
        return problem(StatusCode::NOT_FOUND, "notFound");
    };
    let Ok(bytes) = tokio::fs::read(web.join(name)).await else {
        return problem(StatusCode::NOT_FOUND, "notFound");
    };
    // The build puts a fingerprint into the names below `assets`.
    let keep = if name.starts_with("assets/") {
        "private, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::CACHE_CONTROL, keep),
        ],
        bytes,
    )
        .into_response()
}

fn backend(server: &Server) -> Option<reqwest::Url> {
    let engine = server.app.state::<crate::install::Engine>();
    let endpoint = engine.backend.status().endpoint?;
    crate::validate_base_url(&endpoint).ok()
}
fn client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .read_timeout(Duration::from_secs(60))
        .build()
}

/// A result ComfyUI still holds. Only pictures, video and sound are passed on.
pub async fn result(
    State(server): State<Server>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Some(mut url) = backend(&server).and_then(|base| base.join("view").ok()) else {
        return problem(StatusCode::SERVICE_UNAVAILABLE, "backend");
    };
    // Only these; `preview` and `channel` would make ComfyUI convert the picture.
    let asked = reqwest::Url::parse(&format!("x:?{}", query.unwrap_or_default())).ok();
    for (name, value) in asked.iter().flat_map(|url| url.query_pairs()) {
        if ["filename", "subfolder", "type"].contains(&&*name) {
            url.query_pairs_mut().append_pair(&name, &value);
        }
    }
    let Ok(client) = client() else {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "failed");
    };
    let mut request = client.get(url);
    if let Some(range) = headers.get(header::RANGE) {
        request = request.header(header::RANGE, range);
    }
    let Ok(answer) = request.send().await else {
        return problem(StatusCode::BAD_GATEWAY, "backend");
    };
    let status = answer.status();
    let kind = answer.headers().get(header::CONTENT_TYPE).cloned();
    let shown = kind
        .as_ref()
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| {
            ["image/", "video/", "audio/"]
                .iter()
                .any(|own| kind.starts_with(own))
                && !kind.contains("svg")
        });
    if !status.is_success() || !shown {
        return problem(StatusCode::NOT_FOUND, "file");
    }
    let mut own = HeaderMap::new();
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(value) = answer.headers().get(&name) {
            own.insert(name, value.clone());
        }
    }
    let body = Body::from_stream(
        answer
            .bytes_stream()
            .map(|part| part.map_err(std::io::Error::other)),
    );
    (status, own, body).into_response()
}

/// Asks the node pack whether clips fit together; changes nothing.
pub async fn join_check(State(server): State<Server>, body: Bytes) -> Response {
    let Some(url) =
        backend(&server).and_then(|base| base.join("df_h3_continuity/assembly/preflight").ok())
    else {
        return problem(StatusCode::SERVICE_UNAVAILABLE, "backend");
    };
    let sent = match client() {
        Ok(client) => {
            client
                .post(url)
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
        }
        Err(error) => Err(error),
    };
    let Ok(answer) = sent else {
        return problem(StatusCode::BAD_GATEWAY, "backend");
    };
    let status = answer.status();
    match answer.bytes().await {
        Ok(bytes) if bytes.len() <= MAX_CHECK => (
            status,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response(),
        _ => problem(StatusCode::BAD_GATEWAY, "backend"),
    }
}
