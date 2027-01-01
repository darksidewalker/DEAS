//! The models of a paired compute machine (PLAN B-17c) as placeholders in this machine's own folder: each has the name,
//! the size and the header of the real file and holds no weights (a sparse file takes a few KB). So the model list, family
//! detection, companions and presets work exactly as with files of this machine.
use serde::Deserialize;
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// What DEAS put here itself: only these files are ever replaced or removed.
const INDEX: &str = ".deas-remote-models.json";

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq)]
pub struct Entry {
    pub category: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub modified: u64,
}
#[derive(Deserialize)]
struct Listing {
    models: Vec<Entry>,
}

/// Names as the compute machine spells them, by their form with slashes: Windows and Linux differ in the separator.
static SPELLING: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn plain(name: &str) -> String {
    name.replace('\\', "/")
}

/// Gives the model names inside a job the spelling of the machine that runs it.
pub fn respell(job: &mut serde_json::Value) {
    let guard = SPELLING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(names) = guard.as_ref() {
        walk(job, names);
    }
}
fn walk(value: &mut serde_json::Value, names: &HashMap<String, String>) {
    match value {
        serde_json::Value::String(text) if text.contains(['/', '\\']) => {
            if let Some(name) = names.get(&plain(text)) {
                *text = name.clone();
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(|v| walk(v, names)),
        serde_json::Value::Object(map) => map.values_mut().for_each(|v| walk(v, names)),
        _ => {}
    }
}
fn remember(entries: &[Entry]) {
    *SPELLING.lock().unwrap_or_else(|e| e.into_inner()) = Some(
        entries
            .iter()
            .map(|e| (plain(&e.name), e.name.clone()))
            .collect(),
    );
}
pub fn forget() {
    *SPELLING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Where a listed model belongs below `models`; `None` for a name that would lead elsewhere.
fn place(models: &Path, entry: &Entry) -> Option<PathBuf> {
    let name = plain(&entry.name);
    (crate::settings::MODEL_FOLDERS.contains(&entry.category.as_str())
        && crate::jobs::model_name(&name))
    .then(|| {
        // Lists are compared letter by letter with what the backend names. Linux can keep the backslashes of a
        // Windows machine in the file name; on Windows the interface restores the slashes of a Linux machine.
        let spelled = if cfg!(windows) { &name } else { &entry.name };
        models.join(&entry.category).join(spelled)
    })
}

fn read_index(models: &Path) -> Vec<Entry> {
    std::fs::read(models.join(INDEX))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_placeholder(target: &Path, head: &[u8], size: u64) -> std::io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(windows)]
    crate::win::make_sparse(file.as_file())?;
    file.write_all(head)?;
    file.as_file().set_len(size.max(head.len() as u64))?;
    file.persist(target).map_err(|e| e.error)?;
    Ok(())
}

/// Brings `models` in line with the compute machine behind `base`. Returns the models' names as spelled there.
pub async fn sync(base: &reqwest::Url, models: &Path) -> Result<Vec<String>, String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let url = |path: &str| base.join(path).map_err(|e| e.to_string());
    let reply = client
        .get(url("api/deas/models")?)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if reply.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("The other machine needs DEAS 0.5.0 or newer".into());
    }
    if !reply.status().is_success() {
        return Err(format!("The other machine answered {}", reply.status()));
    }
    let listed = reply
        .json::<Listing>()
        .await
        .map_err(|e| e.without_url().to_string())?
        .models;
    // One at a time: a second one would take the files of the first for the user's own.
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let known = read_index(models);
    let own = |path: &Path| {
        known
            .iter()
            .any(|k| place(models, k).as_deref() == Some(path))
    };
    // A file DEAS did not put here belongs to the user.
    let wanted: Vec<(Entry, PathBuf)> = listed
        .into_iter()
        .filter_map(|entry| place(models, &entry).map(|path| (entry, path)))
        .filter(|(_, path)| own(path) || path.symlink_metadata().is_err())
        .collect();
    std::fs::create_dir_all(models).map_err(|e| e.to_string())?;
    // Recorded before the first file, so that an interrupted run can go on. A changed file is fetched again.
    for (entry, path) in &wanted {
        if !known.contains(entry) {
            let _ = std::fs::remove_file(path);
        }
    }
    for old in &known {
        if let Some(path) = place(models, old).filter(|p| !wanted.iter().any(|(_, w)| w == p)) {
            let _ = std::fs::remove_file(path);
        }
    }
    let kept: Vec<Entry> = wanted.iter().map(|(entry, _)| entry.clone()).collect();
    std::fs::write(
        models.join(INDEX),
        serde_json::to_vec(&kept).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for (entry, path) in &wanted {
        if std::fs::metadata(path).is_ok_and(|m| m.len() == entry.size) {
            continue;
        }
        let mut header = url("api/deas/models/header")?;
        header
            .query_pairs_mut()
            .append_pair("category", &entry.category)
            .append_pair("name", &entry.name);
        let reply = client
            .get(header)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !reply.status().is_success() {
            continue;
        }
        let head = reply
            .bytes()
            .await
            .map_err(|e| e.without_url().to_string())?;
        write_placeholder(path, &head, entry.size).map_err(|e| e.to_string())?;
    }
    remember(&kept);
    Ok(kept.into_iter().map(|entry| entry.name).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::Arc;

    type Listed = Arc<Mutex<Vec<(&'static str, &'static str, u64)>>>;
    fn machine(models: Listed) -> reqwest::Url {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let body = if head.starts_with("GET /api/deas/models ") {
                    let rows: Vec<_> = models
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(c, n, s)| serde_json::json!({"category":c,"name":n,"size":s}))
                        .collect();
                    serde_json::json!({ "models": rows })
                        .to_string()
                        .into_bytes()
                } else {
                    b"HEAD".to_vec()
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        reqwest::Url::parse(&url).unwrap()
    }

    #[tokio::test]
    async fn placeholders_follow_the_other_machine_and_own_files_stay() {
        let far = Arc::new(Mutex::new(vec![
            ("diffusion_models", "H3\\model.safetensors", 20_000_000_000),
            ("loras", "own.safetensors", 10),
            ("loras", "../../evil.safetensors", 10),
            ("custom_nodes", "x.safetensors", 10),
        ]));
        let base = machine(far.clone());
        let tmp = tempfile::tempdir().unwrap();
        let models = tmp.path().join("models");
        std::fs::create_dir_all(models.join("loras")).unwrap();
        std::fs::write(models.join("loras/own.safetensors"), "mine").unwrap();
        let (one, two) = tokio::join!(sync(&base, &models), sync(&base, &models));
        assert_eq!(one.unwrap(), two.unwrap());
        assert_eq!(
            sync(&base, &models).await.unwrap(),
            ["H3\\model.safetensors"]
        );
        let model = models.join("diffusion_models").join(if cfg!(windows) {
            "H3/model.safetensors"
        } else {
            "H3\\model.safetensors"
        });
        let facts = std::fs::metadata(&model).unwrap();
        assert_eq!(facts.len(), 20_000_000_000);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            assert!(facts.blocks() * 512 < 1_000_000, "takes no space");
        }
        assert_eq!(
            std::fs::read(models.join("loras/own.safetensors")).unwrap(),
            b"mine"
        );
        assert!(!tmp.path().join("evil.safetensors").exists());

        let mut job = serde_json::json!({"prompt":{"1":{"inputs":{"unet_name":"H3/model.safetensors","text":"a/b"}}}});
        respell(&mut job);
        assert_eq!(
            job["prompt"]["1"]["inputs"]["unet_name"],
            "H3\\model.safetensors"
        );
        assert_eq!(job["prompt"]["1"]["inputs"]["text"], "a/b");

        *far.lock().unwrap() = vec![];
        assert!(sync(&base, &models).await.unwrap().is_empty());
        assert!(!model.exists() && models.join("loras/own.safetensors").exists());
        forget();
    }
}
