//! Files between the browser and the server: upload, view and download, and a folder list in
//! place of the native file dialog.
use super::http::{problem, Server};
use axum::{
    body::Body,
    extract::{Path as Name, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use deas_headless::Manager;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// The largest single upload: a long video, not a model (those are downloaded by the server).
const MAX_UPLOAD: u64 = 8 << 30;
const UPLOAD_PAUSE: Duration = Duration::from_secs(60);
/// Uploads are only a stop on the way into Input or a project.
const KEEP_UPLOADS: Duration = Duration::from_secs(24 * 3600);
/// Stays free when the size is announced.
const RESERVE: u64 = 1 << 30;
const PIECE: usize = 256 * 1024;
const MAX_LISTED: usize = 5000;

/// What the page may show itself. Everything else, SVG and HTML above all, is only downloaded.
fn viewable(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ending.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        _ => return None,
    })
}

/// One `bytes=` range within `size`; `None` for the whole file, `Err` when it cannot be met.
fn range(value: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(range) = value.and_then(|value| value.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several ranges at once are optional to support; the whole file is a correct answer.
    let Some((from, to)) = range.split_once('-').filter(|_| !range.contains(',')) else {
        return Ok(None);
    };
    let number = |text: &str| text.trim().parse::<u64>().map_err(|_| ());
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (
            size.saturating_sub(number(last)?),
            size.checked_sub(1).ok_or(())?,
        ),
        (from, "") => (number(from)?, size.checked_sub(1).ok_or(())?),
        (from, to) => (
            number(from)?,
            number(to)?.min(size.checked_sub(1).ok_or(())?),
        ),
    };
    if from > to {
        return Err(());
    }
    Ok(Some((from, to)))
}

#[derive(Deserialize)]
pub struct Wanted {
    path: String,
    #[serde(default)]
    download: bool,
}

/// Opens the checked path itself: a link put in its place meanwhile is not followed.
async fn open(path: PathBuf) -> Option<(tokio::fs::File, u64)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Not waiting either: a named pipe would never answer.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = tokio::fs::OpenOptions::from(options)
        .open(path)
        .await
        .ok()?;
    let about = file.metadata().await.ok()?;
    about.is_file().then_some((file, about.len()))
}

pub async fn view(
    State(server): State<Server>,
    Query(wanted): Query<Wanted>,
    headers: HeaderMap,
) -> Response {
    let engine = server.app.state::<crate::install::Engine>();
    let Some(path) = server.approved.check(&engine, Path::new(&wanted.path)) else {
        return problem(StatusCode::FORBIDDEN, "path");
    };
    let kind = viewable(&path).filter(|_| !wanted.download);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file")
        .to_owned();
    let Some((mut file, size)) = open(path).await else {
        return problem(StatusCode::NOT_FOUND, "file");
    };
    let asked = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let part = match range(asked, size) {
        Ok(part) => part,
        Err(()) => {
            let mut response = problem(StatusCode::RANGE_NOT_SATISFIABLE, "range");
            if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            return response;
        }
    };
    let (from, length) = part.map_or((0, size), |(from, to)| (from, to - from + 1));
    if from > 0 && file.seek(std::io::SeekFrom::Start(from)).await.is_err() {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "file");
    }
    let pieces =
        futures_util::stream::unfold((file.take(length), false), |(mut file, end)| async move {
            if end || file.limit() == 0 {
                return None;
            }
            let mut piece = Vec::with_capacity(PIECE);
            match (&mut file).take(PIECE as u64).read_to_end(&mut piece).await {
                Ok(0) => None,
                Ok(_) => Some((Ok(axum::body::Bytes::from(piece)), (file, false))),
                Err(error) => Some((Err(error), (file, true))),
            }
        });
    let mut response = Body::from_stream(pieces).into_response();
    let mut set = |name, value: String| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    };
    set(header::CONTENT_LENGTH, length.to_string());
    set(header::ACCEPT_RANGES, "bytes".into());
    set(
        header::CONTENT_TYPE,
        kind.unwrap_or("application/octet-stream").into(),
    );
    if kind.is_none() {
        set(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{}", encoded(&name)),
        );
    }
    if let Some((from, to)) = part {
        set(header::CONTENT_RANGE, format!("bytes {from}-{to}/{size}"));
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    response
}
fn encoded(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The person's name for the file, without anything that means something in a path.
pub(super) fn safe_name(name: &str) -> Option<String> {
    let path = Path::new(name);
    let stem = crate::media::intake::clean_stem(path.file_stem()?.to_str()?);
    let ending: String = path
        .extension()
        .and_then(|ending| ending.to_str())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    let stem = if stem.trim().is_empty() {
        "file".into()
    } else {
        stem
    };
    Some(if ending.is_empty() {
        stem
    } else {
        format!("{stem}.{}", ending.to_ascii_lowercase())
    })
}

/// Removes uploads older than `age`.
pub fn clean(uploads: &Path, age: Duration) {
    for entry in std::fs::read_dir(uploads).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|about| about.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|passed| passed >= age));
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Which part of a file this is. Proxies limit the size of one request, so large files come in
/// several; `to` is the folder the first answer named.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default)]
    to: Option<uuid::Uuid>,
    #[serde(default)]
    at: u64,
}

/// Stores the body as it arrives and answers with its path, which commands then take.
pub async fn upload(
    State(server): State<Server>,
    Name(name): Name<String>,
    Query(part): Query<Part>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let uploads = server.approved.uploads();
    let Some(name) = safe_name(&name) else {
        return problem(StatusCode::BAD_REQUEST, "name");
    };
    let announced = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
        .unwrap_or(0);
    let free = crate::monitoring::free_bytes(&uploads);
    if part.at.saturating_add(announced) > MAX_UPLOAD
        || free.is_some_and(|free| free < announced.saturating_add(RESERVE))
    {
        return problem(StatusCode::PAYLOAD_TOO_LARGE, "space");
    }
    let id = match part.to {
        Some(id) => id,
        None if part.at != 0 => return problem(StatusCode::BAD_REQUEST, "part"),
        None => {
            let old = uploads.clone();
            let _ = tokio::task::spawn_blocking(move || clean(&old, KEEP_UPLOADS)).await;
            let id = uuid::Uuid::new_v4();
            if tokio::fs::create_dir(uploads.join(id.to_string()))
                .await
                .is_err()
            {
                return problem(StatusCode::INTERNAL_SERVER_ERROR, "write");
            }
            id
        }
    };
    let folder = uploads.join(id.to_string());
    let path = folder.join(name);
    // Also removes a half upload when the browser goes away in the middle.
    let mut unfinished = Unfinished(Some(folder));
    let opened = match part.to {
        None => tokio::fs::File::create_new(&path).await.ok(),
        // Appends only at its end: a part that was sent twice or lost is noticed.
        Some(_) => match tokio::fs::metadata(&path).await {
            Ok(about) if about.is_file() && about.len() == part.at => {
                let mut options = tokio::fs::OpenOptions::new();
                options.append(true).open(&path).await.ok()
            }
            _ => {
                unfinished.0 = None;
                return problem(StatusCode::CONFLICT, "part");
            }
        },
    };
    let Some(file) = opened else {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "write");
    };
    match store(file, part.at, body).await {
        Ok(size) => {
            unfinished.0 = None;
            Json(json!({ "path": path, "size": size, "to": id })).into_response()
        }
        Err((status, word)) => problem(status, word),
    }
}
struct Unfinished(Option<PathBuf>);
impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
async fn store(
    mut file: tokio::fs::File,
    mut size: u64,
    body: Body,
) -> Result<u64, (StatusCode, &'static str)> {
    let write = |_| (StatusCode::INTERNAL_SERVER_ERROR, "write");
    let mut stream = body.into_data_stream();
    loop {
        let piece = match tokio::time::timeout(UPLOAD_PAUSE, stream.next()).await {
            Err(_) => return Err((StatusCode::REQUEST_TIMEOUT, "body")),
            Ok(None) => break,
            Ok(Some(Err(_))) => return Err((StatusCode::BAD_REQUEST, "body")),
            Ok(Some(Ok(piece))) => piece,
        };
        size += piece.len() as u64;
        if size > MAX_UPLOAD {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "space"));
        }
        file.write_all(&piece).await.map_err(write)?;
    }
    file.flush().await.map_err(write)?;
    Ok(size)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    #[serde(default)]
    path: Option<String>,
}
/// Without a path the approved folders, with one what is in it.
pub async fn folders(State(server): State<Server>, body: axum::body::Bytes) -> Response {
    let Ok(Folder { path }) = serde_json::from_slice(&body) else {
        return problem(StatusCode::BAD_REQUEST, "arguments");
    };
    let engine = server.app.state::<crate::install::Engine>().inner().clone();
    let approved = server.approved.clone();
    let work = tokio::task::spawn_blocking(move || {
        let Some(path) = path else {
            let folders: Vec<_> = approved
                .named(&engine)
                .into_iter()
                .map(|(kind, path)| json!({ "kind": kind, "path": path }))
                .collect();
            return Ok(json!({
                "folders": folders,
                "environments": approved.environments(),
            }));
        };
        let place = Path::new(&path);
        let real = match approved.check(&engine, place) {
            Some(real) => real,
            // Only the names of the environments.
            None if approved.lists_environments(place) => approved.environments().to_owned(),
            None => return Err("path"),
        };
        let mut entries = Vec::new();
        let mut more = false;
        for entry in std::fs::read_dir(real).map_err(|_| "file")?.flatten() {
            if entries.len() == MAX_LISTED {
                more = true;
                break;
            }
            // Follows links; one that leads outside is refused when it is opened.
            let Ok(about) = std::fs::metadata(entry.path()) else {
                continue;
            };
            if let Some(name) = entry.file_name().to_str() {
                entries.push((
                    !about.is_dir(),
                    name.to_lowercase(),
                    json!({
                        "name": name,
                        "folder": about.is_dir(),
                        "size": about.len(),
                    }),
                ));
            }
        }
        entries.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let entries: Vec<_> = entries.into_iter().map(|(_, _, entry)| entry).collect();
        Ok(json!({ "path": path, "entries": entries, "more": more }))
    });
    match work.await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err("path")) => problem(StatusCode::FORBIDDEN, "path"),
        Ok(Err(word)) => problem(StatusCode::NOT_FOUND, word),
        Err(_) => problem(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_cut_to_the_file() {
        for (text, want) in [
            (None, Ok(None)),
            (Some("bytes=0-"), Ok(Some((0, 9)))),
            (Some("bytes=2-4"), Ok(Some((2, 4)))),
            (Some("bytes=5-99"), Ok(Some((5, 9)))),
            (Some("bytes=-3"), Ok(Some((7, 9)))),
            (Some("bytes=-99"), Ok(Some((0, 9)))),
            (Some("bytes=10-"), Err(())),
            (Some("bytes=4-2"), Err(())),
            (Some("bytes=x-"), Err(())),
            (Some("bytes=-0"), Err(())),
            (Some("bytes=0-1,3-4"), Ok(None)),
            (Some("items=0-1"), Ok(None)),
        ] {
            assert_eq!(range(text, 10), want, "{text:?}");
        }
        assert_eq!(range(Some("bytes=0-"), 0), Err(()));
    }

    #[test]
    fn upload_names_cannot_leave_their_folder() {
        for (name, want) in [
            ("My clip.MP4", "My clip.mp4"),
            ("../../etc/passwd", "passwd"),
            ("a\0b.png", "a_b.png"),
            (".bashrc", "bashrc"),
            ("a.p/n g", "n g"),
            ("x.p<>g", "x.pg"),
        ] {
            assert_eq!(safe_name(name).as_deref(), Some(want), "{name:?}");
        }
        assert_eq!(safe_name(".."), None);
        assert_eq!(safe_name(""), None);
    }

    #[test]
    fn active_content_is_never_shown() {
        for name in [
            "a.svg",
            "a.html",
            "a.htm",
            "a.xml",
            "a.js",
            "a.pdf",
            "a",
            "a.png.html",
        ] {
            assert_eq!(viewable(Path::new(name)), None, "{name}");
        }
        assert_eq!(viewable(Path::new("a.PNG")), Some("image/png"));
    }
}
