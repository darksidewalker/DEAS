//! DEAS without a window: the shared services behind a login (PLAN B-01, project rules §11).
use deas::server::{self, login::Login, paths::Approved, setup, shared::Shared, web};
use deas_headless::{async_runtime, Builder};
use std::path::{Path, PathBuf};

const HELP: &str = "DEAS server (in development)

Usage: deas-server [options]

  --data FOLDER          settings, logs, history and login
                         (default: deas-server in the user's data folder)
  --folder FOLDER        a folder the browser may use, for models or media outside an
                         environment; can be given several times. This only allows it:
                         choose it as the model folder under Backend
  --environments FOLDER  the folder that holds the environments, not one itself
                         (default: environments in the data folder)
  --listen IP:PORT       default 127.0.0.1:8791, reachable from this machine only
  --public-origin URL    the exact address in the browser, https:// only;
                         needed with one of:
  --tls-cert FILE --tls-key FILE   HTTPS by DEAS itself (PEM files)
  --behind-proxy                   HTTPS by a reverse proxy in front
  --web FOLDER           the built browser interface (default: web beside the program)
  --password-file FILE   sets the password (at least 12 characters)
  --secrets FOLDER       read-only files huggingface, civitai, github with API keys
  --version, --help

The password can also come from DEAS_PASSWORD. Without either, the first start makes
one and shows it once. To set a new one later, start once with a new password.";

#[derive(Debug, Default, PartialEq)]
struct Arguments {
    data: Option<PathBuf>,
    folders: Vec<PathBuf>,
    environments: Option<PathBuf>,
    password_file: Option<PathBuf>,
    web: Option<PathBuf>,
    secrets: Option<PathBuf>,
    certificate: Option<PathBuf>,
    key: Option<PathBuf>,
    network: setup::Options,
}
#[derive(Debug, PartialEq)]
enum Command {
    Run(Box<Arguments>),
    Print(String),
}

fn parse(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Command, String> {
    let mut out = Arguments::default();
    let mut args = args;
    let mut seen = std::collections::HashSet::new();
    while let Some(arg) = args.next() {
        let name = arg
            .to_str()
            .ok_or("An option is not readable text")?
            .to_owned();
        if !seen.insert(name.clone()) && name != "--folder" {
            return Err(format!("{name} is given twice"));
        }
        let mut value = || args.next().ok_or(format!("{name} needs a value"));
        let text = |value: std::ffi::OsString| {
            value
                .into_string()
                .map_err(|_| "A value is not readable text".to_owned())
        };
        match name.as_str() {
            "--help" | "-h" => return Ok(Command::Print(HELP.into())),
            "--version" | "-V" => {
                return Ok(Command::Print(format!(
                    "deas-server {}",
                    env!("CARGO_PKG_VERSION")
                )))
            }
            "--data" => out.data = Some(value()?.into()),
            "--folder" => out.folders.push(value()?.into()),
            "--environments" => out.environments = Some(value()?.into()),
            "--listen" => out.network.listen = Some(text(value()?)?),
            "--public-origin" => out.network.public_origin = Some(text(value()?)?),
            "--tls-cert" => out.certificate = Some(value()?.into()),
            "--tls-key" => out.key = Some(value()?.into()),
            "--behind-proxy" => out.network.behind_proxy = true,
            "--web" => out.web = Some(value()?.into()),
            "--password-file" => out.password_file = Some(value()?.into()),
            "--secrets" => out.secrets = Some(value()?.into()),
            _ => return Err(format!("Unknown option {name}; see --help")),
        }
    }
    if out.certificate.is_some() != out.key.is_some() {
        return Err("--tls-cert and --tls-key belong together".into());
    }
    out.network.tls = out.certificate.is_some();
    Ok(Command::Run(Box::new(out)))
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

/// Tightens a folder that existed before, as far as its owner allows it.
fn check_private(folder: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |folder: &Path| std::fs::metadata(folder).map(|m| m.permissions().mode());
        if mode(folder).is_ok_and(|mode| mode & 0o077 != 0) {
            let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
        }
        // Some volumes ignore modes. Others who can write here could replace the login.
        if mode(folder).is_ok_and(|mode| mode & 0o022 != 0) {
            return Err(format!(
                "{} can be written by other users; use a folder of your own",
                folder.display()
            ));
        }
    }
    let _ = folder;
    Ok(())
}

/// A path without a leading slash must not find anything, and what DEAS installs for itself
/// belongs on the data volume.
fn prepare_process(data: &Path) -> Result<(), String> {
    let empty = data.join("empty");
    create_private(&empty)
        .and_then(|()| std::env::set_current_dir(&empty))
        .map_err(|error| format!("Cannot use {}: {error}", empty.display()))?;
    for (name, folder) in [
        ("DEAS_ANALYSIS_RUNTIME_DIR", "analysis-runtime"),
        ("DEAS_AUDIO_RUNTIME_DIR", "audio-runtime"),
    ] {
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, data.join(folder));
        }
    }
    Ok(())
}

fn password(file: Option<&Path>, variable: Option<String>) -> Result<Option<String>, String> {
    match (file, variable) {
        (Some(_), Some(_)) => Err("Choose --password-file or DEAS_PASSWORD, not both".into()),
        (Some(file), None) => std::fs::read_to_string(file)
            .map(|text| Some(text.trim_end_matches(['\r', '\n']).to_owned()))
            .map_err(|error| format!("Cannot read {}: {error}", file.display())),
        (None, variable) => Ok(variable),
    }
}

fn run(variable: Option<String>) -> Result<(), String> {
    let arguments = match parse(std::env::args_os().skip(1))? {
        Command::Print(text) => {
            println!("{text}");
            return Ok(());
        }
        Command::Run(arguments) => *arguments,
    };
    // Everything that can refuse the start comes before the services do.
    let (address, site) = setup::check(&arguments.network)?;
    let tls = match (&arguments.certificate, &arguments.key) {
        (Some(certificate), Some(key)) => Some(server::tls(certificate, key)?),
        _ => None,
    };
    let data = arguments
        .data
        .or_else(default_data)
        .ok_or("Cannot locate a data folder; pass --data FOLDER")?;
    let data = std::path::absolute(&data)
        .map_err(|error| format!("Cannot use the data folder: {error}"))?;
    create_private(&data).map_err(|error| format!("Cannot create {}: {error}", data.display()))?;
    check_private(&data)?;
    let approved = Approved::new(&data, &arguments.folders, arguments.environments)?;
    let shared = Shared::open(&data)?;
    let given = arguments
        .web
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| format!("Cannot use --web: {error}"))?;
    let named = given.is_some();
    let interface = web::folder(given);
    if named && interface.is_none() {
        return Err("--web holds no built interface (index.html is missing)".into());
    }
    let supplied = password(arguments.password_file.as_deref(), variable)?;
    let (login, generated) = Login::open(&data, supplied)?;
    let secrets = arguments
        .secrets
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| format!("Cannot use the secrets folder: {error}"))?;
    // Before the first use of the runtime, while there is only this thread.
    prepare_process(&data)?;
    deas::install_defaults::keep_environments_in(approved.environments());
    let listener = async_runtime::block_on(tokio::net::TcpListener::bind(address))
        .map_err(|error| format!("Cannot listen on {address}: {error}"))?;

    // Only now is it certain that no other server has this address.
    server::clean_uploads(&approved);
    let auth = deas::auth::AuthState::on_server(&data, secrets.clone());
    let app = deas::manage_services!(Builder::new(data.clone()).map_err(|e| e.to_string())?, auth)
        .build();
    deas::host::start(&app, Some(&data));
    println!("DEAS server {} started", env!("CARGO_PKG_VERSION"));
    println!("Data folder: {}", data.display());
    match &secrets {
        Some(folder) => println!(
            "API keys: read from {}, others from the data folder",
            folder.display()
        ),
        None => println!("API keys: kept in the data folder, readable by this user only"),
    }
    match &site {
        setup::Site::Loopback => println!("Address: http://{address} (this machine only)"),
        setup::Site::Public { origin, .. } => {
            println!("Address: {origin} (listening on {address})")
        }
    }
    if !approved.has_environment() {
        println!(
            "No environment in {} yet, so there is no backend to start.",
            approved.environments().display()
        );
        println!(
            "  Install one in the browser under Backend, or stop the server and name the folder"
        );
        println!("  that holds your existing one: --environments FOLDER");
    }
    if let Some(password) = generated {
        println!("Password, shown only this once: {password}");
    }
    let server = server::Server::new(app.clone(), site, login, approved, shared, interface);
    async_runtime::spawn(server::serve(server, listener, tls));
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
    // Taken out before any thread or program starts, so ComfyUI and its nodes do not inherit it.
    let variable = std::env::var("DEAS_PASSWORD").ok();
    std::env::remove_var("DEAS_PASSWORD");
    match run(variable) {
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
        assert_eq!(args(&[]), Ok(Command::Run(Box::default())));
        let Ok(Command::Run(read)) = args(&[
            "--data",
            "/d",
            "--listen",
            "0.0.0.0:1",
            "--public-origin",
            "https://a.example",
            "--behind-proxy",
        ]) else {
            panic!("refused")
        };
        assert_eq!(read.data, Some("/d".into()));
        assert!(setup::check(&read.network).is_ok());
        assert!(matches!(args(&["--help"]), Ok(Command::Print(_))));
        for bad in [
            &["--data"][..],
            &["--data", "a", "--data", "b"],
            &["--insecure"],
            &["--tls-cert", "a"],
            &["--password", "x"],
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
