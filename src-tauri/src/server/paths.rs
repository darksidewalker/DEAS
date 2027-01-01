//! Which files the browser may name (project rules §11).
//!
//! Every argument of every command is searched for paths and addresses, whatever its name, so a
//! new command or field is covered without anyone thinking of it. The few names in `FREE_TEXT`
//! are the exception: what a person writes there may look like a path and is never opened.
use crate::install::Engine;
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

const FREE_TEXT: &[&str] = &[
    "positivePrompt",
    "negativePrompt",
    "positive",
    "negative",
    "prompt",
    "message",
    "system",
    "lyrics",
    "description",
    "story",
    "idea",
    "notes",
    "note",
    "brief",
    "instruction",
    "guidance",
];
/// Here `root` is a model folder and is checked like any other path; elsewhere it is the open
/// environment.
const MODEL_ROOT: &[&str] = &[
    "native_models_scan",
    "native_models_civitai_ids",
    "native_model_edit_lora",
    "native_model_files_change",
    "native_model_scan_start",
];
pub fn root_is_environment(command: &str) -> bool {
    !MODEL_ROOT.contains(&command)
}
const MAX_DEPTH: usize = 64;

/// What the operator approved at the start.
#[derive(Clone, Debug)]
pub struct Approved {
    data: PathBuf,
    folders: Vec<PathBuf>,
    environments: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum Outside {
    Path,
    Address,
}
impl Outside {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Address => "address",
        }
    }
}

fn real(path: &Path) -> Option<PathBuf> {
    dunce::canonicalize(path).ok()
}
/// Where `path` really lies: links followed in the part that exists; the rest is new.
fn resolve(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let mut existing = path;
    loop {
        // Not `exists`, which is false for a broken link: writing would follow it.
        match std::fs::symlink_metadata(existing) {
            Ok(_) => {
                let rest = path.strip_prefix(existing).ok()?;
                let found = real(existing)?;
                return Some(if rest.as_os_str().is_empty() {
                    found
                } else {
                    found.join(rest)
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                existing = existing.parent()?;
            }
            Err(_) => return None,
        }
    }
}
fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

impl Approved {
    /// `folders` are the operator's, for models and media outside the environments.
    pub fn new(
        data: &Path,
        folders: &[PathBuf],
        environments: Option<PathBuf>,
    ) -> Result<Self, String> {
        let find = |path: &Path| {
            real(path)
                .filter(|path| path.is_dir())
                .ok_or(format!("{} is not an existing folder", path.display()))
        };
        let environments = environments.unwrap_or_else(|| data.join("environments"));
        for own in [
            &environments,
            &data.join("uploads"),
            &data.join("cache"),
            &data.join("projects"),
        ] {
            std::fs::create_dir_all(own)
                .map_err(|error| format!("Cannot create {}: {error}", own.display()))?;
        }
        let data = find(data)?;
        let environments = find(&environments)?;
        let folders = folders
            .iter()
            .map(|folder| find(folder))
            .collect::<Result<Vec<_>, _>>()?;
        for folder in &folders {
            if folder.parent().is_none() {
                return Err("--folder / would open the whole machine".into());
            }
            // The data folder holds the login and the keys, an environment holds programs.
            if overlap(folder, &data) || overlap(folder, &environments) {
                return Err(format!(
                    "--folder {} must not contain the data or environments folder, or lie in one",
                    folder.display()
                ));
            }
        }
        if data.starts_with(&environments) {
            return Err("--environments must not contain the data folder".into());
        }
        Ok(Self {
            data,
            folders,
            environments,
        })
    }
    pub fn uploads(&self) -> PathBuf {
        self.data.join("uploads")
    }
    /// Whether there is anything a backend could be started from.
    pub fn has_environment(&self) -> bool {
        std::fs::read_dir(&self.environments)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.path().join("deas-install.json").is_file())
    }
    pub fn environments(&self) -> &Path {
        &self.environments
    }

    /// The folders shown to the person, by purpose.
    pub fn named(&self, engine: &Engine) -> Vec<(&'static str, PathBuf)> {
        let mut out = Vec::new();
        if let Some(plan) = engine.approved_plan() {
            let environment = PathBuf::from(&plan.request.storage_path);
            // An unreadable settings file opens nothing.
            if let Ok(saved) = crate::settings::read(&environment) {
                let or = |saved: Option<String>, own: &str| {
                    saved.map_or_else(|| environment.join("ComfyUI").join(own), PathBuf::from)
                };
                out.push(("input", or(saved.input, "input")));
                out.push(("output", or(saved.output, "output")));
                out.push(("models", or(saved.models, "models")));
                out.extend(
                    saved
                        .extra_models
                        .into_iter()
                        .map(|path| ("models", path.into())),
                );
            }
        }
        out.push(("projects", self.data.join("projects")));
        out.extend(self.folders.iter().map(|path| ("folder", path.clone())));
        out
    }
    fn roots(&self, engine: &Engine) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self.named(engine).into_iter().map(|(_, p)| p).collect();
        if let Some(plan) = engine.approved_plan() {
            roots.push(Path::new(&plan.request.storage_path).join("ComfyUI/temp"));
        }
        roots.extend([self.uploads(), self.data.join("cache")]);
        // What the picture analysis hands out for display; its programs lie beside these.
        roots.extend(shown_by_analysis(&crate::analysis::runtime_root()));
        roots.iter().filter_map(|root| real(root)).collect()
    }

    /// The real path when it lies in an approved folder. The answer holds for this moment: DEAS
    /// opens the file later, but only someone who may already write there could swap it.
    pub fn check(&self, engine: &Engine, path: &Path) -> Option<PathBuf> {
        self.check_in(&self.roots(engine), path)
    }
    fn check_in(&self, roots: &[PathBuf], path: &Path) -> Option<PathBuf> {
        let path = resolve(path)?;
        let approved = roots.iter().any(|root| path.starts_with(root));
        // Whatever a settings file or a link says: the login and the keys stay closed.
        let private = path.starts_with(&self.data)
            && !["uploads", "cache", "environments", "projects"]
                .iter()
                .any(|open| path.starts_with(self.data.join(open)))
            // The server keeps this one in the data folder, too.
            && !shown_by_analysis(&self.data.join("analysis-runtime"))
                .iter()
                .any(|open| path.starts_with(open));
        (approved && !private).then_some(path)
    }

    /// The environments folder or one environment: may be named as a place, not looked into.
    pub fn holds_environments(&self, path: &Path) -> bool {
        resolve(path).is_some_and(|path| {
            path == self.environments || path.parent() == Some(&self.environments)
        })
    }
    pub fn lists_environments(&self, path: &Path) -> bool {
        resolve(path).is_some_and(|path| path == self.environments)
    }

    /// A new or existing environment: directly in the environments folder.
    /// The file that marks an installed environment. Only its presence is told.
    fn is_marker(&self, path: &str) -> bool {
        let path = Path::new(path);
        path.file_name()
            .is_some_and(|name| name == "deas-install.json")
            && path
                .parent()
                .and_then(Path::to_str)
                .is_some_and(|folder| self.is_environment(folder))
    }
    pub fn is_environment(&self, path: &str) -> bool {
        let path = Path::new(path);
        resolve(path).is_some_and(|path| path.parent() == Some(&self.environments))
    }

    /// Fills in what a command would otherwise choose itself, outside the approved folders: an
    /// empty media path means the home folder there. The check of the arguments cannot see that.
    pub fn fill_in(&self, engine: &Engine, command: &str, args: &mut Map<String, Value>) {
        let empty = |value: Option<&Value>| {
            value
                .and_then(Value::as_str)
                .is_none_or(|path| path.trim().is_empty())
        };
        if command == "native_media_list" && empty(args.get("path")) {
            let places = self.named(engine);
            let wanted = ["output", "folder", "projects"];
            let place = wanted
                .iter()
                .find_map(|kind| places.iter().find(|(own, _)| own == kind));
            if let Some((_, path)) = place {
                args.insert("path".into(), path.to_string_lossy().into());
            }
        }
    }
    /// The way up ends at the approved folders.
    pub fn trim_answer(&self, engine: &Engine, command: &str, answer: &mut Value) {
        if command == "native_media_list" {
            let parent = answer["parent"].as_str().map(Path::new);
            if parent.is_some_and(|parent| self.check(engine, parent).is_none()) {
                answer["parent"] = Value::Null;
            }
        }
    }

    /// `root` and `baseUrl` name what DEAS itself opened and started and are checked before.
    pub fn check_arguments(
        &self,
        engine: &Engine,
        command: &str,
        args: &Map<String, Value>,
    ) -> Result<(), Outside> {
        let roots = self.roots(engine);
        for (name, value) in args {
            match (command, name.as_str()) {
                (_, "baseUrl") => continue,
                (_, "root") if root_is_environment(command) => continue,
                ("native_install_plan", "request") => {
                    let place = value["storagePath"].as_str().unwrap_or_default();
                    if !self.is_environment(place) {
                        return Err(Outside::Path);
                    }
                    for (name, value) in value.as_object().into_iter().flatten() {
                        if name != "storagePath" {
                            self.scan(&roots, name, value, 0)?;
                        }
                    }
                }
                // Often on the own network, so only the machine's own services are refused.
                ("native_llm_write", "config") | ("native_chat_settings_write", "settings") => {
                    for (name, value) in value.as_object().into_iter().flatten() {
                        match value.as_str().and_then(as_address) {
                            Some(address) => {
                                let url = reqwest::Url::parse(&address);
                                if !url.is_ok_and(|url| crate::outbound::check(&url).is_ok()) {
                                    return Err(Outside::Address);
                                }
                            }
                            None => self.scan(&roots, name, value, 0)?,
                        }
                    }
                }
                // Whether an environment is installed, before it is opened.
                ("native_files_present", "paths") => {
                    for path in value.as_array().into_iter().flatten() {
                        if !path.as_str().is_some_and(|path| self.is_marker(path)) {
                            self.scan(&roots, name, path, 0)?;
                        }
                    }
                }
                ("native_install_unfinished", "storagePath")
                | ("native_environment_move", "target") => {
                    if !self.is_environment(value.as_str().unwrap_or_default()) {
                        return Err(Outside::Path);
                    }
                }
                _ => self.scan(&roots, name, value, 0)?,
            }
        }
        Ok(())
    }

    fn scan(
        &self,
        roots: &[PathBuf],
        name: &str,
        value: &Value,
        depth: usize,
    ) -> Result<(), Outside> {
        if depth > MAX_DEPTH {
            return Err(Outside::Path);
        }
        match value {
            Value::String(_) if FREE_TEXT.contains(&name) => Ok(()),
            Value::String(text) => self.scan_text(roots, name, text, depth),
            Value::Array(list) => list
                .iter()
                .try_for_each(|value| self.scan(roots, name, value, depth + 1)),
            Value::Object(map) => map.iter().try_for_each(|(name, value)| {
                // Some maps use paths as names.
                self.scan_text(roots, "", name, depth)?;
                self.scan(roots, name, value, depth + 1)
            }),
            _ => Ok(()),
        }
    }

    fn scan_text(
        &self,
        roots: &[PathBuf],
        name: &str,
        text: &str,
        depth: usize,
    ) -> Result<(), Outside> {
        // Some commands trim, so what is hidden behind a blank counts too.
        let text = text.trim();
        // A saved film or grid travels as text and names files.
        if text.starts_with(['{', '[']) {
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                return self.scan(roots, name, &value, depth + 1);
            }
        }
        if let Some(address) = as_address(text) {
            return if public(&address) {
                Ok(())
            } else {
                Err(Outside::Address)
            };
        }
        if text.split(['/', '\\']).any(|part| part == "..") || text.contains('\0') {
            return Err(Outside::Path);
        }
        if looks_absolute(text) && self.check_in(roots, Path::new(text)).is_none() {
            return Err(Outside::Path);
        }
        Ok(())
    }
}

/// The pictures the analysis hands out; the rest of its folder are programs and models.
fn shown_by_analysis(root: &Path) -> [PathBuf; 3] {
    ["inbox", "frames", "frame-strips"].map(|name| root.join(name))
}

fn looks_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.starts_with(['/', '\\', '~'])
        || (bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

/// Anything of the form `scheme://`; `file://` is an address here, and never a public one.
fn as_address(text: &str) -> Option<String> {
    let (scheme, _) = text.split_once("://")?;
    (!scheme.is_empty()
        && scheme.len() <= 16
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)))
    .then(|| text.to_owned())
}
/// No name or number of this machine or its network. A public name can still point inside; the
/// commands that contact freely chosen addresses therefore stay refused (B-01c).
fn public(address: &str) -> bool {
    use reqwest::Url;
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() {
        return false;
    }
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    let host = host.trim_matches(['[', ']']);
    // A number of any spelling was already normalised by `Url`; public services have names.
    host.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && ![".local", ".internal", ".lan", ".localhost", ".home.arpa"]
            .iter()
            .any(|end| host.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Place {
        _dir: tempfile::TempDir,
        base: PathBuf,
        approved: Approved,
    }
    fn place() -> Place {
        let dir = tempfile::tempdir().unwrap();
        let base = real(dir.path()).unwrap();
        for folder in ["data", "media", "private"] {
            std::fs::create_dir(base.join(folder)).unwrap();
        }
        std::fs::write(base.join("media/a.png"), "x").unwrap();
        std::fs::write(base.join("private/key"), "x").unwrap();
        std::fs::write(base.join("data/server-login.json"), "x").unwrap();
        let approved = Approved::new(&base.join("data"), &[base.join("media")], None).unwrap();
        Place {
            _dir: dir,
            base,
            approved,
        }
    }
    impl Place {
        fn text(&self, path: &str) -> String {
            self.base.join(path).to_str().unwrap().to_owned()
        }
        fn args(&self, command: &str, args: Value) -> Result<(), Outside> {
            self.approved
                .check_arguments(&Engine::default(), command, args.as_object().unwrap())
        }
        fn one(&self, value: Value) -> Result<(), Outside> {
            self.args("native_x", json!({ "anything": value }))
        }
    }

    #[test]
    fn only_approved_folders_can_be_named_at_any_depth() {
        let p = place();
        for good in [
            "media",
            "media/a.png",
            "media/new/file.png",
            "data/uploads/x",
        ] {
            assert_eq!(p.one(json!(p.text(good))), Ok(()), "{good}");
        }
        for bad in [
            "private/key",
            "",
            "data",
            "data/server-login.json",
            "media2/x",
        ] {
            let bad = p.text(bad);
            for value in [
                json!(bad),
                json!([bad]),
                json!({"a": [{"b": bad}]}),
                json!({ bad.clone(): 1 }),
                json!(format!("  {bad}")),
                json!(json!({"items": [{"path": bad}]}).to_string()),
            ] {
                assert_eq!(p.one(value.clone()), Err(Outside::Path), "{value}");
            }
        }
        for bad in [
            "/etc/passwd",
            "/",
            "~/x",
            "~",
            "\\\\host\\share",
            "C:\\Windows",
            "c:/x",
            "../x",
            "a/../../x",
            "a\\..\\x",
            "..",
            "x\0y",
        ] {
            assert_eq!(p.one(json!(bad)), Err(Outside::Path), "{bad}");
        }
        assert_eq!(
            p.one(json!(format!("{}/../private/key", p.text("media")))),
            Err(Outside::Path)
        );
        for text in ["a.png", "sub/a.png", "sdxl", "1..2", "a/...", ""] {
            assert_eq!(p.one(json!(text)), Ok(()), "{text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_an_approved_folder_are_followed_and_refused() {
        use std::os::unix::fs::symlink;
        let p = place();
        symlink(p.base.join("private"), p.base.join("media/link")).unwrap();
        symlink(p.base.join("private/none"), p.base.join("media/broken")).unwrap();
        symlink(
            p.base.join("data/server-login.json"),
            p.base.join("media/login"),
        )
        .unwrap();
        for bad in [
            "media/link",
            "media/link/key",
            "media/link/new",
            "media/broken",
            "media/login",
        ] {
            assert_eq!(p.one(json!(p.text(bad))), Err(Outside::Path), "{bad}");
        }
        // A link that stays inside is fine.
        symlink(p.base.join("media/a.png"), p.base.join("media/b.png")).unwrap();
        assert_eq!(p.one(json!(p.text("media/b.png"))), Ok(()));
    }

    #[test]
    fn written_text_is_free_but_only_under_its_names() {
        let p = place();
        let args = json!({"intent": {"positivePrompt": "/imagine a cat ../ and http://localhost"}});
        assert_eq!(p.args("native_workbench_run", args), Ok(()));
        // The exemption is for text, not for what hangs below that name.
        assert!(p.one(json!({"prompt": {"file": "/etc/passwd"}})).is_err());
    }

    #[test]
    fn internal_addresses_are_refused() {
        let p = place();
        for good in ["https://civitai.com/models/1", "https://huggingface.co/a/b"] {
            assert_eq!(p.one(json!(good)), Ok(()), "{good}");
        }
        for bad in [
            "http://169.254.169.254/latest",
            "http://127.0.0.1:8188",
            "http://localhost/x",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://[::1]/",
            "http://[::ffff:169.254.169.254]/",
            "http://nas.local/",
            "http://metadata.google.internal/",
            "http://metadata.google.internal./",
            "http://router/",
            "https://a:b@civitai.com/",
            "file:///etc/passwd",
            "ftp://example.com/",
            " http://localhost/",
        ] {
            assert_eq!(p.one(json!(bad)), Err(Outside::Address), "{bad}");
        }
    }

    #[test]
    fn the_model_root_is_an_approved_folder() {
        let p = place();
        for command in MODEL_ROOT {
            assert!(crate::server::commands::find(command).is_some_and(|c| c.run.is_some()));
            assert_eq!(p.args(command, json!({"root": p.text("media")})), Ok(()));
            assert!(p.args(command, json!({"root": p.text("private")})).is_err());
        }
    }

    #[test]
    fn a_language_model_may_be_on_the_own_network_but_not_a_metadata_service() {
        let p = place();
        let write = |url: &str| {
            p.args(
                "native_llm_write",
                json!({"config": {"provider": "openai", "baseUrl": url}}),
            )
        };
        for good in [
            "http://127.0.0.1:11434",
            "http://nas.lan:8080/v1",
            "https://api.example.com",
        ] {
            assert_eq!(write(good), Ok(()), "{good}");
        }
        for bad in [
            "http://169.254.169.254/v1",
            "http://[fe80::1]/",
            "/etc/passwd",
        ] {
            assert!(write(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_empty_media_path_never_means_the_home_folder() {
        let p = place();
        let engine = Engine::default();
        for empty in [
            json!({}),
            json!({"path": ""}),
            json!({"path": "  "}),
            json!({"path": null}),
        ] {
            let mut args = empty.as_object().unwrap().clone();
            p.approved.fill_in(&engine, "native_media_list", &mut args);
            assert_eq!(args["path"], p.text("media"));
        }
        let mut answer = json!({"path": p.text("media"), "parent": p.text("")});
        p.approved
            .trim_answer(&engine, "native_media_list", &mut answer);
        assert_eq!(answer["parent"], Value::Null);
        let mut answer = json!({"parent": p.text("media")});
        p.approved
            .trim_answer(&engine, "native_media_list", &mut answer);
        assert_eq!(answer["parent"], p.text("media"));
    }

    /// Without this no still of a video could be shown or marked in the browser.
    #[test]
    fn stills_of_the_analysis_are_open_although_they_lie_in_the_data_folder() {
        let p = place();
        let runtime = p.base.join("data/analysis-runtime");
        let mut roots = shown_by_analysis(&runtime).to_vec();
        // Even if a wider folder were approved by mistake, the rest stays closed.
        roots.push(p.base.join("data"));
        for (path, open) in [
            ("frames/a/clip-f0001.png", true),
            ("inbox/a.png", true),
            ("venv/bin/python", false),
            ("../server-login.json", false),
        ] {
            let path = runtime.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            if !path.exists() {
                std::fs::write(&path, "x").unwrap();
            }
            let found = p.approved.check_in(&roots, &path);
            assert_eq!(found.is_some(), open, "{}", path.display());
        }
    }

    #[test]
    fn environments_lie_directly_in_their_folder() {
        let p = place();
        let plan = |path: String, folders: Value| {
            p.args(
                "native_install_plan",
                json!({"request": {"storagePath": path, "folders": folders}}),
            )
        };
        assert_eq!(plan(p.text("data/environments/new"), json!(null)), Ok(()));
        assert_eq!(
            plan(
                p.text("data/environments/new"),
                json!({"models": p.text("media")})
            ),
            Ok(())
        );
        for bad in [
            "data/environments",
            "data/environments/a/b",
            "media/x",
            "data/x",
            "private",
        ] {
            assert!(plan(p.text(bad), json!(null)).is_err(), "{bad}");
        }
        assert!(plan(p.text("data/environments/new"), json!({"input": "/etc"})).is_err());
        assert!(p
            .args("native_install_plan", json!({"request": {}}))
            .is_err());
        assert!(p
            .args(
                "native_environment_move",
                json!({"target": p.text("media/x")})
            )
            .is_err());
    }

    #[test]
    fn an_installed_environment_can_be_recognised_and_nothing_else() {
        let p = place();
        let present = |path: &str| p.args("native_files_present", json!({"paths": [p.text(path)]}));
        assert_eq!(present("data/environments/one/deas-install.json"), Ok(()));
        for bad in [
            "data/environments/one/x.json",
            "data/deas-install.json",
            "private/deas-install.json",
        ] {
            assert!(present(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_operator_cannot_open_the_login_by_accident() {
        let p = place();
        let data = p.base.join("data");
        for bad in [
            "/",
            p.base.to_str().unwrap(),
            &p.text("data"),
            &p.text("data/uploads"),
            &p.text("none"),
        ] {
            assert!(Approved::new(&data, &[bad.into()], None).is_err(), "{bad}");
        }
        assert!(Approved::new(&data, &[], Some(p.base.clone())).is_err());
    }
}
