//! Recipe profiles (docs/STUDIO.md, PLAN MD-06): the profile data lives in Studio's preferences; this module only reads the
//! file stamps that show whether a profile's files are still the ones it was checked with, and moves a profile as a small
//! JSON text file. No model content, path or credential is written.
use crate::downloads::models::model_stamp;
use std::path::Path;

const MAX_TEXT: u64 = 64 * 1024;
/// A profile names at most one model, its second noise model and five companions; a list holds 100 profiles.
const MAX_FILES: usize = 700;

fn log(operation: &str, outcome: &str) {
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!("ERROR: Recipe profile {operation}: {outcome}"),
    );
}

/// Size and modification time of listed model files; `null` for a file that is gone or no model file.
#[tauri::command]
pub async fn native_model_stamps(paths: Vec<String>) -> Result<Vec<Option<String>>, String> {
    if paths.len() > MAX_FILES {
        return Err("Too many model files".into());
    }
    tokio::task::spawn_blocking(move || paths.iter().map(|p| model_stamp(Path::new(p))).collect())
        .await
        .map_err(|_| "Model stamp task failed".into())
}

fn title(value: &str) -> Result<(), String> {
    if value.chars().count() > 240 || value.chars().any(char::is_control) {
        return Err("Invalid dialog title".into());
    }
    Ok(())
}

/// Writes a profile to a file the user picks; `false` when the dialog was cancelled.
#[tauri::command]
pub async fn native_recipe_profile_export(
    title: String,
    name: String,
    text: String,
) -> Result<bool, String> {
    self::title(&title)?;
    if text.len() as u64 > MAX_TEXT {
        return Err("Profile exceeds the size limit".into());
    }
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(60)
        .collect();
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("JSON", &["json"])
        .set_file_name(format!("{name}.deas-profile.json"))
        .save_file()
        .await
    else {
        return Ok(false);
    };
    std::fs::write(file.path(), text).map_err(|e| {
        log("export", "file could not be written");
        format!("Cannot write the profile: {e}")
    })?;
    Ok(true)
}

fn read(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut text = String::new();
    file.take(MAX_TEXT + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_TEXT {
        return Err("larger than 64 KiB".into());
    }
    Ok(text)
}

/// Text of a profile file the user picks, for Studio to validate; `null` when the dialog was cancelled.
#[tauri::command]
pub async fn native_recipe_profile_import(title: String) -> Result<Option<String>, String> {
    self::title(&title)?;
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("JSON", &["json"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    read(file.path()).map(Some).map_err(|e| {
        log("import", "file is unreadable, not text or above 64 KiB");
        format!("Cannot read the profile: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stamps_follow_replaced_files_and_leave_out_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("a.safetensors");
        std::fs::write(&model, b"one").unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, b"one").unwrap();
        let at = |p: &Path| p.to_str().unwrap().to_owned();
        let ask = || {
            native_model_stamps(vec![
                at(&model),
                at(&text),
                at(&dir.path().join("gone.safetensors")),
                "relative.safetensors".into(),
            ])
        };
        let first = ask().await.unwrap();
        assert!(first[0].is_some());
        assert_eq!(first[1..], [None, None, None]);
        assert_eq!(ask().await.unwrap(), first);
        // Same length, later time: a swapped model of the same architecture has the same size.
        std::fs::write(&model, b"two").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&model)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
            .unwrap();
        assert_ne!(ask().await.unwrap()[0], first[0]);
        assert!(native_model_stamps(vec![String::new(); MAX_FILES + 1])
            .await
            .is_err());
    }

    #[test]
    fn profile_files_are_bounded_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.json");
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(read(&path).unwrap(), "{}");
        std::fs::write(&path, vec![b' '; MAX_TEXT as usize + 1]).unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(read(&path).is_err());
        assert!(title("a\nb").is_err());
    }
}
