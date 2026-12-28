//! DEAS without a window (PLAN B-01). So far it only starts the shared services: it opens no
//! network port of its own, and the Agent API stays on loopback when its settings enable it.
use deas_headless::{async_runtime, Builder};
use std::path::{Path, PathBuf};

const HELP: &str = "DEAS server (in development)

Usage: deas-server [--data FOLDER]

  --data FOLDER  where DEAS keeps its settings, logs and history
                 (default: deas-server in the user's data folder)
  --version      print the version
  --help         print this help

It has no browser interface yet and opens no public port.";

#[derive(Debug, PartialEq)]
enum Command {
    Run(Option<PathBuf>),
    Print(String),
}

fn parse(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Command, String> {
    let mut data = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(Command::Print(HELP.into())),
            Some("--version" | "-V") => {
                return Ok(Command::Print(format!(
                    "deas-server {}",
                    env!("CARGO_PKG_VERSION")
                )))
            }
            Some("--data") if data.is_none() => {
                data = Some(PathBuf::from(args.next().ok_or("--data needs a folder")?));
            }
            _ => return Err(format!("Unknown or repeated option: {}", arg.display())),
        }
    }
    Ok(Command::Run(data))
}

/// Never the desktop app's folder: both may run at the same time.
fn default_data() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
    }?;
    Some(base.join("deas-server"))
}

/// The folder will hold credentials, so a new one is readable by its owner only.
fn create_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(folder)
}

async fn stop_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

fn run() -> Result<(), String> {
    let data = match parse(std::env::args_os().skip(1))? {
        Command::Print(text) => {
            println!("{text}");
            return Ok(());
        }
        Command::Run(data) => data
            .or_else(default_data)
            .ok_or("Cannot locate a data folder; pass --data FOLDER")?,
    };
    let data = std::path::absolute(&data)
        .map_err(|error| format!("Cannot use the data folder: {error}"))?;
    create_private(&data).map_err(|error| format!("Cannot create {}: {error}", data.display()))?;
    let app =
        deas::manage_services!(Builder::new(data.clone()).map_err(|e| e.to_string())?).build();
    deas::host::start(&app, Some(&data));
    println!(
        "DEAS server {} started; data: {}",
        env!("CARGO_PKG_VERSION"),
        data.display()
    );
    let stopped = async_runtime::block_on(stop_signal());
    println!("DEAS server is stopping");
    {
        use deas_headless::Manager;
        app.state::<deas::jobs::Jobs>().flush_history();
    }
    deas::host::stop(&app);
    stopped.map_err(|error| format!("Cannot wait for the stop signal: {error}"))
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("deas-server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Command, String> {
        parse(list.iter().map(|arg| (*arg).into()))
    }

    #[test]
    fn options_are_read_and_unknown_ones_refused() {
        assert_eq!(args(&[]), Ok(Command::Run(None)));
        assert_eq!(args(&["--data", "/d"]), Ok(Command::Run(Some("/d".into()))));
        assert!(matches!(args(&["--help"]), Ok(Command::Print(_))));
        for bad in [
            &["--data"][..],
            &["--data", "a", "--data", "b"],
            &["--listen"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_new_data_folder_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("a/b");
        create_private(&data).unwrap();
        let mode = std::fs::metadata(&data).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
