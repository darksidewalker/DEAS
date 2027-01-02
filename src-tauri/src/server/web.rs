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
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex, time::Duration};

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

/// Text shrinks to about a third, which matters over the internet. Each built file is compressed
/// once; its name changes with its content.
async fn compressed(name: &str, bytes: Vec<u8>) -> Result<Bytes, Vec<u8>> {
    static KEPT: Mutex<BTreeMap<String, Bytes>> = Mutex::new(BTreeMap::new());
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = kept().get(name) {
        return Ok(found.clone());
    }
    let (packed, bytes) = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut pack = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = pack.write_all(&bytes).and_then(|()| pack.finish());
        (packed, bytes)
    })
    .await
    .map_err(|_| Vec::new())?;
    let Ok(packed) = packed else {
        return Err(bytes);
    };
    let packed = Bytes::from(packed);
    kept().insert(name.to_owned(), packed.clone());
    Ok(packed)
}
/// Whether the browser takes gzip; `gzip;q=0` says no.
fn takes_gzip(headers: &HeaderMap) -> bool {
    let accepted = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    accepted.split(',').any(|entry| {
        let mut parts = entry.split(';').map(str::trim);
        parts.next() == Some("gzip")
            && !parts.any(|part| {
                part.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            })
    })
}

pub async fn page(State(server): State<Server>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(web) = &server.web else {
        return match uri.path() {
            "/" => super::login_page::without_interface(&headers),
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
    let head = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::CACHE_CONTROL, keep),
        (header::VARY, "accept-encoding"),
    ];
    // Pictures and fonts are packed already.
    let text = kind.starts_with("text/") || kind == "application/json" || kind.ends_with("+xml");
    if text && name.starts_with("assets/") && bytes.len() > 1024 && takes_gzip(&headers) {
        return match compressed(name, bytes).await {
            Ok(packed) => (head, [(header::CONTENT_ENCODING, "gzip")], packed).into_response(),
            Err(bytes) if bytes.is_empty() => problem(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
            Err(bytes) => (head, bytes).into_response(),
        };
    }
    (head, bytes).into_response()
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
    let Some(mut url) = backend(&server).and_then(|base| base.join("api/view").ok()) else {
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
        backend(&server).and_then(|base| base.join("api/df_h3_continuity/assembly/preflight").ok())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_is_sent_only_to_browsers_that_take_it() {
        let takes = |value: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static(value));
            takes_gzip(&headers)
        };
        for good in ["gzip", "br, gzip;q=0.8", "deflate,gzip"] {
            assert!(takes(good), "{good}");
        }
        for bad in ["", "br", "gzip;q=0", "gzip; q=0.0", "x-gzip2"] {
            assert!(!takes(bad), "{bad}");
        }
        assert!(!takes_gzip(&HeaderMap::new()));
    }
}
