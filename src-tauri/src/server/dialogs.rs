//! File dialogs answered by the browser page that started the command.
use super::{
    events::Events,
    files,
    http::{problem, Page, Server, Session},
    login::Key,
    paths::Approved,
};
use axum::{
    body::Bytes,
    extract::{Path as Name, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension,
};
use deas_headless::{
    dialog::{Answer, Dialogs, Kind, Question},
    Manager,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;

/// A page that was closed never answers.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
const MAX_OPEN: usize = 32;

/// These return before their file is written, so it cannot be handed to the browser afterwards.
const WRITES_LATER: &[&str] = &["native_tve_finish_start", "native_video_assembly_start"];

struct Open {
    session: Key,
    page: Page,
    question: Question,
    later: bool,
    answer: oneshot::Sender<Answer>,
    downloads: Downloads,
}
pub type Downloads = Arc<Mutex<Vec<PathBuf>>>;
#[derive(Clone, Default)]
pub struct Waiting(Arc<Mutex<HashMap<String, Open>>>);

/// The dialogs of one running command.
pub struct Asking {
    pub waiting: Waiting,
    pub events: Events,
    pub session: Key,
    pub page: Page,
    pub command: &'static str,
    /// Files to send to the browser once the command is done.
    pub downloads: Downloads,
}
/// Takes the question back when the command ends or gives up.
struct Closing<'a>(&'a Waiting, String);
impl Drop for Closing<'_> {
    fn drop(&mut self) {
        self.0
             .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}
impl Dialogs for Asking {
    fn ask(&self, question: Question) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
        Box::pin(async move {
            let id = super::login::random_token().ok()?;
            let later = WRITES_LATER.contains(&self.command);
            let (sender, receiver) = oneshot::channel();
            {
                let mut open = self.waiting.0.lock().unwrap_or_else(|e| e.into_inner());
                if open.len() >= MAX_OPEN {
                    return None;
                }
                open.insert(
                    id.clone(),
                    Open {
                        session: self.session,
                        page: self.page.clone(),
                        question: question.clone(),
                        later,
                        answer: sender,
                        downloads: Arc::clone(&self.downloads),
                    },
                );
            }
            let closing = Closing(&self.waiting, id);
            self.events.send_one(
                self.session,
                &self.page,
                "dialog",
                &json!({ "id": closing.1, "question": question, "download": !later }),
            );
            tokio::time::timeout(PATIENCE, receiver).await.ok()?.ok()?
        })
    }
}

/// The questions this page still has to answer: one may be lost while its connection was gone.
pub async fn open(
    State(server): State<Server>,
    Extension(Session(session)): Extension<Session>,
    Extension(page): Extension<Page>,
) -> Response {
    let open = server.dialogs.0.lock().unwrap_or_else(|e| e.into_inner());
    let list: Vec<_> = open
        .iter()
        .filter(|(_, open)| open.session == session && open.page == page)
        .map(|(id, open)| json!({ "id": id, "question": open.question, "download": !open.later }))
        .collect();
    axum::Json(list).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Reply {
    Cancel,
    Yes,
    /// Existing files or a folder.
    Paths(Vec<String>),
    /// A file to write into a folder of the server.
    Save {
        folder: String,
        name: String,
    },
    /// A file to write for the browser to fetch.
    Download {
        name: String,
    },
}

fn plain(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}
fn wanted(question: &Question, path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    let ending = ending.unwrap_or_default().to_ascii_lowercase();
    question.filters.is_empty()
        || question
            .filters
            .iter()
            .flat_map(|filter| &filter.endings)
            .any(|own| own == "*" || own.to_ascii_lowercase() == ending)
}

/// The answer the command gets, or why the page has to ask again.
fn decide(
    approved: &Approved,
    engine: &crate::install::Engine,
    question: &Question,
    later: bool,
    reply: Reply,
) -> Result<(Answer, Option<PathBuf>), &'static str> {
    // The path itself, not where links lead: the services compare and show it.
    let inside = |path: &str| {
        let path = Path::new(path);
        approved
            .check(engine, path)
            .map(|real| (path.to_owned(), real))
    };
    Ok(match (question.kind, reply) {
        (_, Reply::Cancel) => (None, None),
        (Kind::Confirm, Reply::Yes) => (Some(Vec::new()), None),
        (Kind::Folder, Reply::Paths(paths)) => {
            let [path] = &paths[..] else {
                return Err("arguments");
            };
            let place = Path::new(path);
            // A place for environments may be chosen, though not looked into.
            let path = match inside(path) {
                Some((path, real)) if real.is_dir() => path,
                None if approved.holds_environments(place) => place.to_owned(),
                _ => return Err("path"),
            };
            (Some(vec![path]), None)
        }
        (Kind::File | Kind::Files, Reply::Paths(paths)) => {
            if paths.is_empty() || (question.kind == Kind::File && paths.len() > 1) {
                return Err("arguments");
            }
            let mut out = Vec::new();
            for path in &paths {
                match inside(path) {
                    Some((path, real)) if real.is_file() => {
                        if !wanted(question, &path) {
                            return Err("kind");
                        }
                        out.push(path);
                    }
                    _ => return Err("path"),
                }
            }
            (Some(out), None)
        }
        (Kind::Save, Reply::Save { folder, name }) => {
            let (folder, real) = inside(&folder).ok_or("path")?;
            if !plain(&name) || !real.is_dir() {
                return Err("name");
            }
            let path = folder.join(name);
            // A link of that name could lead outside.
            approved.check(engine, &path).ok_or("path")?;
            (Some(vec![path]), None)
        }
        (Kind::Save, Reply::Download { name }) if !later => {
            let name = files::safe_name(&name).ok_or("name")?;
            let folder = approved.uploads().join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir(&folder).map_err(|_| "write")?;
            let path = folder.join(name);
            (Some(vec![path.clone()]), Some(path))
        }
        _ => return Err("arguments"),
    })
}

pub async fn answer(
    State(server): State<Server>,
    Extension(Session(session)): Extension<Session>,
    Name(id): Name<String>,
    body: Bytes,
) -> Response {
    let Ok(reply) = serde_json::from_slice::<Reply>(&body) else {
        return problem(StatusCode::BAD_REQUEST, "arguments");
    };
    let found = {
        let open = server.dialogs.0.lock().unwrap_or_else(|e| e.into_inner());
        open.get(&id)
            .filter(|open| open.session == session)
            .map(|open| (open.question.clone(), open.later))
    };
    let Some((question, later)) = found else {
        return problem(StatusCode::NOT_FOUND, "dialog");
    };
    let engine = server.app.state::<crate::install::Engine>().inner().clone();
    let approved = server.approved.clone();
    let decided =
        tokio::task::spawn_blocking(move || decide(&approved, &engine, &question, later, reply))
            .await
            .unwrap_or(Err("failed"));
    let (answer, download) = match decided {
        Ok(decided) => decided,
        Err(word) => return problem(StatusCode::FORBIDDEN, word),
    };
    let open = server
        .dialogs
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    let Some(open) = open else {
        return problem(StatusCode::NOT_FOUND, "dialog");
    };
    if let Some(path) = download {
        open.downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(path);
    }
    let _ = open.answer.send(answer);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::Engine;

    fn question(kind: Kind, endings: &[&str]) -> Question {
        Question {
            kind,
            title: "t".into(),
            text: String::new(),
            filters: if endings.is_empty() {
                Vec::new()
            } else {
                vec![deas_headless::dialog::Filter {
                    name: "f".into(),
                    endings: endings.iter().map(|e| (*e).to_owned()).collect(),
                }]
            },
            name: String::new(),
            folder: None,
        }
    }

    #[test]
    fn answers_stay_in_the_approved_folders_and_fit_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(dir.path()).unwrap();
        for folder in ["data", "media/sub", "private"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        for file in ["media/a.json", "media/b.png", "private/c.json"] {
            std::fs::write(base.join(file), "x").unwrap();
        }
        let approved = Approved::new(&base.join("data"), &[base.join("media")], None).unwrap();
        let text = |path: &str| base.join(path).to_str().unwrap().to_owned();
        let ask = |kind, later, reply| {
            decide(
                &approved,
                &Engine::default(),
                &question(kind, &["json"]),
                later,
                reply,
            )
        };
        let paths = |list: &[&str]| Reply::Paths(list.iter().map(|path| text(path)).collect());
        let save = |folder: &str, name: &str| Reply::Save {
            folder: text(folder),
            name: name.into(),
        };
        let good = |answer: Result<(Answer, Option<PathBuf>), _>| answer.unwrap().0.unwrap();

        assert_eq!(
            good(ask(Kind::File, false, paths(&["media/a.json"]))),
            [base.join("media/a.json")]
        );
        assert_eq!(ask(Kind::File, false, paths(&["media/b.png"])), Err("kind"));
        for bad in [
            "private/c.json",
            "media/none.json",
            "media/sub",
            "data/server-login.json",
        ] {
            assert_eq!(ask(Kind::File, false, paths(&[bad])), Err("path"), "{bad}");
        }
        assert!(ask(Kind::File, false, paths(&["media/a.json", "media/a.json"])).is_err());
        assert!(ask(Kind::Files, false, paths(&[])).is_err());

        assert_eq!(
            good(ask(Kind::Folder, false, paths(&["media/sub"]))),
            [base.join("media/sub")]
        );
        assert!(ask(Kind::Folder, false, paths(&["data/environments"])).is_ok());
        for bad in ["private", "data", "media/a.json", ""] {
            assert!(ask(Kind::Folder, false, paths(&[bad])).is_err(), "{bad}");
        }

        assert_eq!(
            good(ask(Kind::Save, true, save("media", "new.json"))),
            [base.join("media/new.json")]
        );
        assert!(ask(Kind::Save, false, save("private", "new.json")).is_err());
        for bad in ["../private/x.json", "", "..", "a/b", "a\\b", "a\nb"] {
            assert!(
                ask(Kind::Save, false, save("media", bad)).is_err(),
                "{bad:?}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("private/new"), base.join("media/link")).unwrap();
            assert_eq!(ask(Kind::Save, false, save("media", "link")), Err("path"));
        }

        let (answer, download) = ask(
            Kind::Save,
            false,
            Reply::Download {
                name: "../x.json".into(),
            },
        )
        .unwrap();
        assert_eq!(answer.unwrap(), [download.clone().unwrap()]);
        assert!(download.unwrap().starts_with(approved.uploads()));
        assert!(ask(
            Kind::Save,
            true,
            Reply::Download {
                name: "x.json".into()
            }
        )
        .is_err());

        assert_eq!(
            ask(Kind::Confirm, false, Reply::Yes).unwrap().0,
            Some(vec![])
        );
        assert!(ask(Kind::File, false, Reply::Yes).is_err());
        assert_eq!(ask(Kind::Confirm, false, Reply::Cancel).unwrap().0, None);
    }
}
