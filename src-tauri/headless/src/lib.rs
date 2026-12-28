//! Stands in for Tauri in the server build (PLAN B-01).
//!
//! The DEAS services use a small part of Tauri: shared state, data folders, background tasks,
//! events and the `command` attribute. This crate offers exactly that under the same names, and
//! `deas` binds it as `tauri` when it is built without the `desktop` feature. The services stay
//! one source for both hosts, and the server needs no display, GTK or WebView.
//!
//! Keep it that small. Something only a desktop can do belongs behind `desktop`, not in here.
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

pub use deas_headless_macros::command;
// `deas` binds this crate as `rfd` too.
pub use dialog::{
    AsyncFileDialog, AsyncMessageDialog, FileHandle, MessageButtons, MessageDialogResult, MessageLevel,
};

pub mod async_runtime;
pub mod call;
pub mod dialog;
pub mod ipc;
pub mod path;

type States = HashMap<TypeId, Box<dyn Any + Send + Sync>>;
type Listener = Box<dyn Fn(&str, &serde_json::Value) + Send + Sync>;

#[derive(Debug)]
pub struct Error(&'static str);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Error {}

/// Collects the shared state before anything can read it.
pub struct Builder {
    states: States,
    data_dir: PathBuf,
}
impl Builder {
    /// Everything DEAS writes for itself goes below `data_dir`, which must be absolute.
    pub fn new(data_dir: PathBuf) -> Result<Self, Error> {
        if !data_dir.is_absolute() {
            return Err(Error("the data folder must be an absolute path"));
        }
        Ok(Self {
            states: HashMap::new(),
            data_dir,
        })
    }
    /// Like Tauri, the first value of a type wins.
    pub fn manage<T: Send + Sync + 'static>(mut self, state: T) -> Self {
        self.states
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(state));
        self
    }
    pub fn build(self) -> AppHandle {
        AppHandle(Arc::new(Inner {
            states: self.states,
            data_dir: self.data_dir,
            listeners: RwLock::new(Vec::new()),
        }))
    }
}

struct Inner {
    states: States,
    data_dir: PathBuf,
    listeners: RwLock<Vec<Listener>>,
}

#[derive(Clone)]
pub struct AppHandle(Arc<Inner>);
impl AppHandle {
    /// Receives every event the services emit.
    pub fn on_event(&self, listener: impl Fn(&str, &serde_json::Value) + Send + Sync + 'static) {
        self.0
            .listeners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(Box::new(listener));
    }
}

/// Shared state, borrowed from the handle.
pub struct State<'r, T: Send + Sync + 'static>(&'r T);
impl<'r, T: Send + Sync + 'static> State<'r, T> {
    #[allow(clippy::should_implement_trait)]
    pub fn inner(&self) -> &'r T {
        self.0
    }
}
impl<T: Send + Sync + 'static> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}
impl<T: Send + Sync + 'static> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Send + Sync + 'static> Copy for State<'_, T> {}

pub trait Manager {
    fn app_handle(&self) -> &AppHandle;

    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>> {
        self.app_handle()
            .0
            .states
            .get(&TypeId::of::<T>())
            .and_then(|state| state.downcast_ref())
            .map(State)
    }
    /// Panics when `T` was never managed: a programming error, as in Tauri.
    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.try_state().unwrap_or_else(|| {
            panic!(
                "state of type {} is not managed",
                std::any::type_name::<T>()
            )
        })
    }
    fn path(&self) -> path::PathResolver<'_> {
        path::PathResolver::new(&self.app_handle().0.data_dir)
    }
}
impl Manager for AppHandle {
    fn app_handle(&self) -> &AppHandle {
        self
    }
}

pub trait Emitter {
    fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), Error>;
}
impl Emitter for AppHandle {
    fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) -> Result<(), Error> {
        let payload = serde_json::to_value(payload)
            .map_err(|_| Error("the event cannot be written as JSON"))?;
        for listener in self
            .0
            .listeners
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            listener(event, &payload);
        }
        Ok(())
    }
}

#[cfg(test)]
extern crate self as deas_headless;

/// The one interface a server has. Services only ask it for its name and its app.
#[derive(Clone)]
pub struct WebviewWindow(AppHandle);
impl WebviewWindow {
    pub fn new(app: AppHandle) -> Self {
        Self(app)
    }
    pub fn label(&self) -> &str {
        "main"
    }
}
impl Manager for WebviewWindow {
    fn app_handle(&self) -> &AppHandle {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn root() -> PathBuf {
        std::env::temp_dir().join("deas-headless-test")
    }

    #[test]
    fn state_is_shared_between_clones_and_the_first_value_wins() {
        let app = Builder::new(root())
            .unwrap()
            .manage(Mutex::new(1))
            .manage(Mutex::new(5))
            .build();
        *app.state::<Mutex<i32>>().lock().unwrap() += 1;
        assert_eq!(*app.clone().state::<Mutex<i32>>().lock().unwrap(), 2);
        assert!(app.try_state::<String>().is_none());
    }

    #[test]
    fn folders_stay_below_the_data_folder_and_relative_ones_are_refused() {
        let app = Builder::new(root()).unwrap().build();
        for folder in [
            app.path().app_data_dir(),
            app.path().app_local_data_dir(),
            app.path().app_cache_dir(),
        ] {
            assert!(folder.unwrap().starts_with(root()));
        }
        assert!(Builder::new("relative".into()).is_err());
    }

    #[test]
    fn events_reach_every_listener() {
        let app = Builder::new(root()).unwrap().build();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..2 {
            let seen = Arc::clone(&seen);
            app.on_event(move |name, value| {
                seen.lock().unwrap().push(format!("{name} {value}"));
            });
        }
        app.emit("progress", 3).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["progress 3", "progress 3"]);
    }

    #[command]
    fn native_sync(state: State<'_, Mutex<i32>>, step_size: i32, note: Option<String>) -> String {
        let mut value = state.lock().unwrap();
        *value += step_size;
        format!("{value} {note:?}")
    }
    #[command]
    async fn native_stream(
        state: State<'_, Mutex<i32>>,
        on_event: ipc::Channel<i32>,
    ) -> Result<(), String> {
        let value = *state.lock().unwrap();
        on_event.send(value).map_err(|e| e.to_string())?;
        Err("refused".into())
    }

    #[test]
    fn a_generated_caller_reads_arguments_and_streams_parts() {
        let parts = Arc::new(Mutex::new(Vec::new()));
        let app = Builder::new(root()).unwrap().manage(Mutex::new(1)).build();
        let call = |args: serde_json::Value| call::Call {
            app: app.clone(),
            args: args.as_object().unwrap().clone(),
            parts: {
                let parts = Arc::clone(&parts);
                Arc::new(move |id, part| {
                    parts.lock().unwrap().push(format!("{id} {part}"));
                    Ok(())
                })
            },
        };
        let run = |reply| async_runtime::block_on(reply);
        assert_eq!(native_sync::ARGS, ["stepSize", "note"]);
        assert_eq!(
            run(native_sync::run(call(serde_json::json!({"stepSize": 2})))).unwrap(),
            "3 None"
        );
        for bad in [serde_json::json!({}), serde_json::json!({"stepSize": "2"})] {
            assert!(run(native_sync::run(call(bad))).is_err());
        }
        assert_eq!(
            run(native_stream::run(call(serde_json::json!({"onEvent": "c1"})))),
            Err("refused".into())
        );
        assert_eq!(*parts.lock().unwrap(), ["c1 3"]);
    }

    #[test]
    fn background_work_needs_no_running_runtime() {
        let work = async_runtime::spawn_blocking(|| 7);
        assert_eq!(async_runtime::block_on(work).unwrap(), 7);
    }
}
