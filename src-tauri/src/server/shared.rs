//! What the desktop interface keeps in the browser's own storage (settings, drafts), kept on the
//! server so that every browser of the owner shows the same.
//!
//! Every entry has a number that grows with each change. A page sends the number it knows; if
//! another page was faster, its change is refused and shown to the person instead of winning
//! silently.
use super::http::{problem, Page, Server};
use axum::{
    body::Body,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const FILE: &str = "server-interface.json";
const MAX_BYTES: usize = 32 << 20;
const MAX_ENTRIES: usize = 2000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `None` keeps the number of a removed entry.
    value: Option<String>,
    number: u64,
}
type Entries = BTreeMap<String, Entry>;
#[derive(Clone)]
pub struct Shared {
    path: Arc<PathBuf>,
    entries: Arc<Mutex<Entries>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    key: String,
    value: Option<String>,
    /// The number this page knows; 0 when the entry is new to it.
    number: u64,
}

impl Shared {
    pub fn open(data: &Path) -> Result<Self, String> {
        let path = data.join(FILE);
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
                format!("{} is damaged; move it away to start fresh", path.display())
            })?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Entries::new(),
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        };
        Ok(Self {
            path: Arc::new(path),
            entries: Arc::new(Mutex::new(entries)),
        })
    }
    fn all(&self) -> Entries {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    /// The changed entries, and those where another page was faster.
    fn change(&self, changes: Vec<Change>) -> Result<(Entries, Entries), &'static str> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (mut next, mut done, mut late) = (entries.clone(), Entries::new(), Entries::new());
        for change in changes {
            if !change.key.starts_with("deas") || change.key.len() > 256 {
                return Err("key");
            }
            let current = next.get(&change.key);
            if current.map_or(0, |entry| entry.number) != change.number {
                if let Some(current) = current.filter(|entry| entry.value != change.value) {
                    late.insert(change.key, current.clone());
                    continue;
                }
            }
            let number = current.map_or(0, |entry| entry.number) + 1;
            let entry = Entry {
                value: change.value,
                number,
            };
            next.insert(change.key.clone(), entry.clone());
            done.insert(change.key, entry);
        }
        if !done.is_empty() {
            let bytes = serde_json::to_vec(&next).map_err(|_| "write")?;
            if bytes.len() > MAX_BYTES || next.len() > MAX_ENTRIES {
                return Err("space");
            }
            super::login::write_private(&self.path, &bytes).map_err(|_| "write")?;
            *entries = next;
        }
        Ok((done, late))
    }
}

pub async fn read(State(server): State<Server>) -> Response {
    Json(json!({ "entries": server.shared.all() })).into_response()
}

pub async fn write(
    State(server): State<Server>,
    Extension(page): Extension<Page>,
    body: Body,
) -> Response {
    let Ok(bytes) = axum::body::to_bytes(body, MAX_BYTES).await else {
        return problem(StatusCode::PAYLOAD_TOO_LARGE, "space");
    };
    let Ok(changes) = serde_json::from_slice::<Vec<Change>>(&bytes) else {
        return problem(StatusCode::BAD_REQUEST, "arguments");
    };
    let shared = server.shared.clone();
    match tokio::task::spawn_blocking(move || shared.change(changes)).await {
        Ok(Ok((done, late))) => {
            if !done.is_empty() {
                let keys: Vec<_> = done.keys().collect();
                server
                    .events
                    .send_all("shared", &json!({ "page": page.0, "keys": keys }));
            }
            Json(json!({ "done": done, "late": late })).into_response()
        }
        Ok(Err(word)) => problem(StatusCode::UNPROCESSABLE_ENTITY, word),
        Err(_) => problem(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(key: &str, value: Option<&str>, number: u64) -> Vec<Change> {
        vec![Change {
            key: key.into(),
            value: value.map(Into::into),
            number,
        }]
    }

    #[test]
    fn a_slower_page_never_overwrites_silently() {
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::open(dir.path()).unwrap();
        assert_eq!(
            shared.change(change("deas.a", Some("1"), 0)).unwrap().0["deas.a"].number,
            1
        );
        // Another page that never saw it, and one that saw an older one.
        for number in [0, 7] {
            let (done, late) = shared.change(change("deas.a", Some("2"), number)).unwrap();
            assert!(done.is_empty());
            assert_eq!(late["deas.a"].value.as_deref(), Some("1"));
        }
        // The same value is no conflict.
        assert!(shared
            .change(change("deas.a", Some("1"), 0))
            .unwrap()
            .1
            .is_empty());
        let number = shared.all()["deas.a"].number;
        shared.change(change("deas.a", None, number)).unwrap();
        // A removal counts as a change too.
        assert_eq!(
            shared
                .change(change("deas.a", Some("3"), number))
                .unwrap()
                .1
                .len(),
            1
        );
        assert_eq!(Shared::open(dir.path()).unwrap().all(), shared.all());
    }

    #[test]
    fn only_deas_entries_are_kept_and_a_damaged_file_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::open(dir.path()).unwrap();
        assert_eq!(shared.change(change("other", Some("1"), 0)), Err("key"));
        let large = "x".repeat(MAX_BYTES);
        assert_eq!(
            shared.change(change("deas.a", Some(&large), 0)),
            Err("space")
        );
        assert!(shared.all().is_empty());
        std::fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(Shared::open(dir.path()).is_err());
    }
}
