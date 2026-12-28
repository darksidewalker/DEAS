//! The network side of the server: every request passes `guard` before anything reads it.
use super::{
    commands::{self, Class},
    dialogs::{Asking, Downloads, Waiting},
    events::Events,
    files,
    login::{Key, Login, Refusal},
    paths::{root_is_environment, Approved},
    secrets,
    setup::Site,
    shared::Shared,
    web,
};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use deas_headless::{call::Call, AppHandle, Manager};
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// A slower answer is announced in the event stream and fetched then. Browsers open only six
/// connections to one server: requests that wait would block everything else, such as the question
/// whether the backend runs. Proxies end long requests, too.
const WAIT: Duration = Duration::from_millis(40);
/// How long an answer nobody fetched is kept.
const KEEP: Duration = Duration::from_secs(10 * 60);
/// How long one that was fetched stays, in case it got lost on the way.
const KEEP_FETCHED: Duration = Duration::from_secs(30);
const MAX_CALLS: usize = 128;
/// Running ones and answers that wait to be fetched.
const MAX_KEPT: usize = 1024;
const MAX_LOGIN_BODY: usize = 8 * 1024;
const MAX_CALL_BODY: usize = 32 * 1024 * 1024;
const BODY_TIME: Duration = Duration::from_secs(120);

/// The address that opened the connection. Behind a proxy that is the proxy: forwarded headers
/// are never read, because anyone can send them.
#[derive(Clone, Copy)]
pub struct Peer(pub IpAddr);

type Outcome = Option<Result<Value, Value>>;
struct Pending {
    session: Key,
    done: tokio::sync::watch::Receiver<Outcome>,
    finished: Option<Instant>,
    fetched: Option<Instant>,
}

#[derive(Clone)]
pub struct Server {
    pub app: AppHandle,
    pub site: Site,
    pub login: Login,
    pub events: Events,
    pub approved: Approved,
    pub dialogs: Waiting,
    pub shared: Shared,
    /// The built interface, when there is one.
    pub web: Option<Arc<std::path::PathBuf>>,
    calls: Arc<Mutex<HashMap<String, Pending>>>,
    wait: Duration,
}

#[derive(Clone, Copy)]
pub struct Session(pub Key);

/// One open page, by a name it made up: tabs share the session, but not dialogs and answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Page(pub String);
impl Page {
    const HEADER: &'static str = "x-deas-page";
    fn of(request: &Request) -> Self {
        let header = request.headers().get(Self::HEADER);
        // An event stream cannot send headers.
        let query = request
            .uri()
            .query()
            .and_then(|query| query.split('&').find_map(|pair| pair.strip_prefix("page=")));
        let name = header.and_then(|name| name.to_str().ok()).or(query);
        Self(
            name.unwrap_or_default()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(64)
                .collect(),
        )
    }
}

impl Server {
    pub fn new(
        app: AppHandle,
        site: Site,
        login: Login,
        approved: Approved,
        shared: Shared,
        web: Option<std::path::PathBuf>,
    ) -> Self {
        let events = Events::new();
        let all = events.clone();
        app.on_event(move |name, payload| all.send_all(name, payload));
        Self {
            app,
            site,
            login,
            events,
            approved,
            dialogs: Waiting::default(),
            shared,
            web: web.map(Arc::new),
            calls: Arc::default(),
            // Tests share one large log and a busy machine; those about waiting set their own.
            wait: if cfg!(test) {
                Duration::from_secs(30)
            } else {
                WAIT
            },
        }
    }
    pub fn router(self) -> Router {
        Router::new()
            .route("/health", get(|| async { "ok" }))
            .route("/login", get(login_page).post(log_in))
            .route("/login.css", get(login_style))
            .route("/", get(web::page))
            .route("/api/session", get(session_state))
            .route("/api/logout", post(log_out))
            .route("/api/logout-all", post(log_out_all))
            .route("/api/confirm", post(confirm))
            .route("/api/command/{name}", post(command))
            .route("/api/call/{id}", post(call_result))
            .route("/api/events", get(events))
            .route("/api/file", get(files::view))
            .route("/api/upload/{name}", post(files::upload))
            .route("/api/folders", post(files::folders))
            .route("/api/dialogs", get(super::dialogs::open))
            .route("/api/dialog/{id}", post(super::dialogs::answer))
            .route(
                "/api/shared",
                get(super::shared::read).post(super::shared::write),
            )
            .route("/api/backend/view", get(web::result))
            .route("/api/backend/join-check", post(web::join_check))
            .fallback(get(web::page))
            .layer(axum::middleware::from_fn_with_state(self.clone(), guard))
            .with_state(self)
    }
    fn session_cookie(&self) -> &'static str {
        if self.site.secure() {
            "__Host-deas"
        } else {
            "deas-local"
        }
    }
    fn browser_cookie(&self) -> &'static str {
        if self.site.secure() {
            "__Host-deas-browser"
        } else {
            "deas-local-browser"
        }
    }
    /// Plain HTTP exists only on this machine, where browsers refuse `Secure` in part.
    fn set_cookie(&self, name: &str, value: &str, seconds: u64) -> HeaderValue {
        let secure = if self.site.secure() { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{name}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}{secure}"
        ))
        .unwrap_or(HeaderValue::from_static(""))
    }
}

fn log(text: &str) {
    crate::logs::push(crate::logs::Source::Deas, text);
}
pub(super) fn problem(status: StatusCode, word: &str) -> Response {
    (status, Json(json!({ "error": word }))).into_response()
}
fn text_header<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> Option<&'a str> {
    // Two values of a header that decides something are an attack or a broken proxy.
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().split_once('=').filter(|(key, _)| *key == name))
        .map(|(_, value)| value)
}

/// What anyone may ask for without a session.
fn is_open(method: &Method, path: &str) -> bool {
    matches!(
        (method.as_str(), path),
        ("GET" | "HEAD", "/health" | "/login" | "/login.css") | ("POST", "/login")
    )
}

async fn guard(State(server): State<Server>, mut request: Request, next: Next) -> Response {
    let mut response = match admit(&server, &mut request) {
        Ok(()) => next.run(request).await,
        Err(refusal) => *refusal,
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        // Not `no-referrer`: with it browsers send the login form as `Origin: null`.
        (header::REFERRER_POLICY, "same-origin"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        // The interface brings its own policy, and its files may be kept.
        headers.entry(name).or_insert(HeaderValue::from_static(value));
    }
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    if server.site.secure() {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
}

/// A wrong `--public-origin` or a proxy that changes the name looks like a broken server from
/// outside, so the log names both. At most once a minute: anyone can cause it.
fn tell_host(site: &Site, host: &str) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
        return;
    }
    *last = Some(Instant::now());
    let shown: String = host
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(120)
        .collect();
    let own = match site {
        Site::Loopback => "localhost",
        Site::Public { host, .. } => host,
    };
    log(&format!(
        "WARN server refused a request for \"{shown}\"; it answers only for \"{own}\""
    ));
}

/// Host, then Origin, then session. No route decides about these itself.
fn admit(server: &Server, request: &mut Request) -> Result<(), Box<Response>> {
    let headers = request.headers();
    let host = text_header(headers, &header::HOST).unwrap_or_default();
    if !server.site.host_allowed(host) {
        tell_host(&server.site, host);
        return Err(problem(StatusCode::MISDIRECTED_REQUEST, "host").into());
    }
    let reading = matches!(*request.method(), Method::GET | Method::HEAD);
    // A present Origin must be right in any case; whatever changes something must carry one.
    let origin_ok = match text_header(headers, &header::ORIGIN) {
        Some(origin) => server.site.origin_allowed(origin, host),
        None => reading && !headers.contains_key(header::ORIGIN),
    };
    if !origin_ok {
        return Err(problem(StatusCode::FORBIDDEN, "origin").into());
    }
    if is_open(request.method(), request.uri().path()) {
        return Ok(());
    }
    let session =
        cookie(headers, server.session_cookie()).and_then(|token| server.login.session(token));
    match session {
        Some(key) => {
            let page = Page::of(request);
            request.extensions_mut().insert(Session(key));
            request.extensions_mut().insert(page);
            Ok(())
        }
        None if reading && request.uri().path() == "/" => Err(Box::new(
            (StatusCode::SEE_OTHER, [(header::LOCATION, "/login")]).into_response(),
        )),
        None => Err(problem(StatusCode::UNAUTHORIZED, "session").into()),
    }
}

async fn read_body(body: Body, limit: usize) -> Result<axum::body::Bytes, Response> {
    match tokio::time::timeout(BODY_TIME, axum::body::to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(_)) => Err(problem(StatusCode::PAYLOAD_TOO_LARGE, "body")),
        Err(_) => Err(problem(StatusCode::REQUEST_TIMEOUT, "body")),
    }
}

fn page(status: StatusCode, content: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        format!(
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>DEAS</title><link rel=\"stylesheet\" href=\"/login.css\"><main><h1>DEAS</h1>{content}</main></html>"
        ),
    )
        .into_response()
}
fn login_form(status: StatusCode, message: &str) -> Response {
    page(
        status,
        &format!(
            "<p role=\"status\">{message}</p><form method=\"post\" action=\"/login\"><label for=\"password\">Password</label><input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required autofocus><button>Log in</button></form>"
        ),
    )
}
async fn login_page() -> Response {
    login_form(StatusCode::OK, "")
}
async fn login_style() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        "body{margin:0;min-height:100vh;display:grid;place-items:center;background:#171b1e;color:#e8ecef;font:16px system-ui,sans-serif}main{width:min(22rem,90vw)}label,input,button{display:block;width:100%;box-sizing:border-box}input,button{margin-top:.5rem;padding:.7rem;border-radius:.4rem;border:1px solid #4a555d;background:#20262a;color:inherit;font:inherit}button{margin-top:1rem;background:#2f6f9f;cursor:pointer}p{min-height:1.5em}",
    )
        .into_response()
}
pub(super) fn without_interface() -> Response {
    page(
        StatusCode::OK,
        "<p>The server is running and you are logged in. The files of the browser interface are missing: they belong in the folder web beside the program.</p>",
    )
}

fn seconds(wait: Duration) -> u64 {
    wait.as_secs() + 1
}

async fn log_in(
    State(server): State<Server>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let bytes = match read_body(body, MAX_LOGIN_BODY).await {
        Ok(bytes) => bytes,
        Err(refusal) => return refusal,
    };
    let password = reqwest::Url::parse(&format!(
        "form:?{}",
        String::from_utf8_lossy(&bytes).replace('#', "%23")
    ))
    .ok()
    .and_then(|form| {
        form.query_pairs()
            .find(|(key, _)| key == "password")
            .map(|(_, value)| value.into_owned())
    });
    let Some(password) = password else {
        return login_form(StatusCode::BAD_REQUEST, "Enter the password.");
    };
    let browser = cookie(&headers, server.browser_cookie());
    match server.login.log_in(password, browser, peer).await {
        Ok(entry) => {
            log("INFO: server login accepted");
            let mut response = (StatusCode::SEE_OTHER, [(header::LOCATION, "/")]).into_response();
            let cookies = response.headers_mut();
            let session = server.set_cookie(server.session_cookie(), &entry.session, 7 * 86400);
            cookies.append(header::SET_COOKIE, session);
            if let Some(browser) = &entry.browser {
                let known = server.set_cookie(server.browser_cookie(), browser, 365 * 86400);
                cookies.append(header::SET_COOKIE, known);
            }
            response
        }
        Err(Refusal::Wrong) => {
            log("WARN server login refused: wrong password");
            login_form(StatusCode::UNAUTHORIZED, "Wrong password.")
        }
        Err(Refusal::Wait(wait)) => {
            let wait = seconds(wait);
            let mut response = login_form(
                StatusCode::TOO_MANY_REQUESTS,
                &format!("Too many attempts. Try again in {wait} seconds."),
            );
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, wait.into());
            response
        }
        Err(Refusal::Failed) => login_form(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The login failed. Try again.",
        ),
    }
}

async fn session_state(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
) -> Response {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "confirmed": server.login.is_confirmed(&key),
    }))
    .into_response()
}
async fn log_out(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
) -> Response {
    server.login.log_out(&key);
    gone(&server)
}
async fn log_out_all(State(server): State<Server>) -> Response {
    server.login.end_all();
    log("INFO: all server sessions ended");
    gone(&server)
}
fn gone(server: &Server) -> Response {
    let cookie = server.set_cookie(server.session_cookie(), "", 0);
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

async fn confirm(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let bytes = match read_body(body, MAX_LOGIN_BODY).await {
        Ok(bytes) => bytes,
        Err(refusal) => return refusal,
    };
    let Some(password) = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|value| Some(value.get("password")?.as_str()?.to_owned()))
    else {
        return problem(StatusCode::BAD_REQUEST, "password");
    };
    let browser = cookie(&headers, server.browser_cookie());
    match server.login.confirm(&key, password, browser, peer).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(Refusal::Wrong) => {
            log("WARN server confirmation refused: wrong password");
            problem(StatusCode::FORBIDDEN, "password")
        }
        Err(Refusal::Wait(wait)) => {
            let mut response = problem(StatusCode::TOO_MANY_REQUESTS, "wait");
            let wait = seconds(wait);
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, wait.into());
            response
        }
        Err(Refusal::Failed) => problem(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
    }
}

async fn arguments_belong_here(
    server: &Server,
    command: &'static str,
    args: &Map<String, Value>,
) -> Result<(), &'static str> {
    let engine = server.app.state::<crate::install::Engine>().inner().clone();
    own_places(&server.approved, &engine, command, args)?;
    let (approved, args) = (server.approved.clone(), args.clone());
    // Looks at the disk, so not on a network thread.
    tokio::task::spawn_blocking(move || {
        approved
            .check_arguments(&engine, command, &args)
            .map_err(|outside| outside.word())
    })
    .await
    .unwrap_or(Err("path"))
}

/// `root` and `baseUrl` name what DEAS itself opened and started, never something else.
fn own_places(
    approved: &Approved,
    engine: &crate::install::Engine,
    command: &str,
    args: &Map<String, Value>,
) -> Result<(), &'static str> {
    let root = args
        .get("root")
        .filter(|root| !root.is_null() && root_is_environment(command));
    if let Some(root) = root {
        // One in the environments folder may be read before it is opened.
        let own = engine.environment_root().ok();
        let known = |root: &str| {
            own.as_deref() == Some(std::path::Path::new(root)) || approved.is_environment(root)
        };
        if !root.as_str().is_some_and(known) {
            return Err("environment");
        }
    }
    if let Some(base) = args.get("baseUrl").filter(|base| !base.is_null()) {
        let own = engine.backend.status().endpoint;
        let parse = |text: &str| crate::validate_base_url(text).ok();
        let own = own.as_deref().and_then(parse);
        if own.is_none() || base.as_str().and_then(parse) != own {
            return Err("backend");
        }
    }
    Ok(())
}

async fn command(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
    Extension(page): Extension<Page>,
    Path(name): Path<String>,
    body: Body,
) -> Response {
    let Some(command) = commands::find(&name) else {
        return problem(StatusCode::NOT_FOUND, "unknownCommand");
    };
    let run = match (command.class, command.run) {
        (Class::Refused(reason), _) => return refused(reason),
        (_, None) => return refused("desktopOnly"),
        (Class::Host, _) if !server.login.is_confirmed(&key) => {
            return problem(StatusCode::FORBIDDEN, "confirm")
        }
        (_, Some(run)) => run,
    };
    let bytes = match read_body(body, MAX_CALL_BODY).await {
        Ok(bytes) => bytes,
        Err(refusal) => return refusal,
    };
    let mut args =
        match serde_json::from_slice::<Value>(if bytes.is_empty() { b"{}" } else { &bytes }) {
            Ok(Value::Object(args)) => args,
            _ => return problem(StatusCode::BAD_REQUEST, "arguments"),
        };
    let engine = server.app.state::<crate::install::Engine>().inner().clone();
    server.approved.fill_in(&engine, command.name, &mut args);
    if let Err(word) = arguments_belong_here(&server, command.name, &args).await {
        // The interface asks every few seconds while no backend runs; that is no incident.
        if word != "backend" {
            log(&format!("WARN server refused {}: {word}", command.name));
        }
        return problem(StatusCode::FORBIDDEN, word);
    }
    if let Err(word) = secrets::restore(command.name, &mut args) {
        return problem(StatusCode::FORBIDDEN, word);
    }
    let keys = secrets::known(&server.app, command.name, &args);
    let Ok(id) = super::login::random_token() else {
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "failed");
    };
    let (sender, receiver) = tokio::sync::watch::channel(None);
    {
        let mut calls = server.calls.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        calls.retain(|_, call| {
            if call.finished.is_none() && call.done.borrow().is_some() {
                call.finished = Some(now);
            }
            call.finished.is_none_or(|at| now - at < KEEP)
                && call.fetched.is_none_or(|at| now - at < KEEP_FETCHED)
        });
        if calls.len() >= MAX_KEPT {
            calls.retain(|_, call| call.fetched.is_none());
        }
        let running = calls.values().filter(|call| call.finished.is_none());
        if running.count() >= MAX_CALLS || calls.len() >= MAX_KEPT {
            return problem(StatusCode::SERVICE_UNAVAILABLE, "busy");
        }
        calls.insert(
            id.clone(),
            Pending {
                session: key,
                done: receiver,
                finished: None,
                fetched: None,
            },
        );
    }
    if command.class == Class::Host {
        log(&format!("INFO: server host control: {}", command.name));
    }
    let downloads = Downloads::default();
    let asking = Arc::new(Asking {
        waiting: server.dialogs.clone(),
        events: server.events.clone(),
        session: key,
        page: page.clone(),
        command: command.name,
        downloads: Arc::clone(&downloads),
    });
    let (parts, own) = (server.events.clone(), page.clone());
    let reply = run(Call {
        app: server.app.clone(),
        args,
        parts: Arc::new(move |channel, part| {
            parts.send_one(
                key,
                &own,
                "channel",
                &json!({ "id": channel, "part": part }),
            );
            Ok(())
        }),
    });
    // On its own, as in the desktop app: a lost connection never stops a started command.
    let work = tokio::spawn(deas_headless::dialog::with(asking, reply));
    let approved = server.approved.clone();
    let events = server.events.clone();
    let (started, wait, call) = (Instant::now(), server.wait, id.clone());
    tokio::spawn(async move {
        let mut result = work
            .await
            .unwrap_or_else(|_| Err("The command stopped unexpectedly".into()));
        match &mut result {
            Ok(value) | Err(value) => secrets::hide(value, &keys),
        }
        if let Ok(value) = &mut result {
            approved.trim_answer(&engine, command.name, value);
        }
        let written = std::mem::take(&mut *downloads.lock().unwrap_or_else(|e| e.into_inner()));
        for path in written.into_iter().filter(|path| path.is_file()) {
            events.send_one(key, &page, "download", &json!({ "path": path }));
        }
        sender.send_replace(Some(result));
        // Early rather than late: the page remembers one it does not wait for yet.
        if started.elapsed() * 2 >= wait {
            events.send_one(key, &page, "answered", &json!({ "call": call }));
        }
    });
    let response = wait_for(&server, id.clone(), key, server.wait).await;
    // Only a page that was told to come back asks again. The interface polls all the time, and
    // its many small answers would pile up otherwise.
    if response.status() != StatusCode::ACCEPTED {
        let mut calls = server.calls.lock().unwrap_or_else(|e| e.into_inner());
        calls.remove(&id);
    }
    response
}
fn refused(reason: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({ "error": "refused", "reason": reason })),
    )
        .into_response()
}

async fn call_result(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
    Path(id): Path<String>,
) -> Response {
    let response = wait_for(&server, id.clone(), key, Duration::ZERO).await;
    if !matches!(
        response.status(),
        StatusCode::ACCEPTED | StatusCode::NOT_FOUND
    ) {
        let mut calls = server.calls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(call) = calls.get_mut(&id) {
            call.fetched.get_or_insert_with(Instant::now);
        }
    }
    response
}

/// 200 with the value, 422 with the command's own error, or 202 with the id to ask again. An
/// answer stays for a while, so one lost on the way can be asked for once more; the command
/// itself never runs twice.
async fn wait_for(server: &Server, id: String, key: Key, wait: Duration) -> Response {
    let receiver = {
        let calls = server.calls.lock().unwrap_or_else(|e| e.into_inner());
        calls
            .get(&id)
            .filter(|call| call.session == key)
            .map(|call| call.done.clone())
    };
    let Some(mut receiver) = receiver else {
        return problem(StatusCode::NOT_FOUND, "call");
    };
    let outcome = tokio::time::timeout(wait, receiver.wait_for(Option::is_some)).await;
    let outcome = match outcome {
        Err(_) => return (StatusCode::ACCEPTED, Json(json!({ "call": id }))).into_response(),
        Ok(outcome) => outcome.ok().and_then(|value| value.clone()),
    };
    match outcome {
        Some(Ok(value)) => Json(json!({ "call": id, "value": value })).into_response(),
        Some(Err(error)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "call": id, "error": "command", "detail": error })),
        )
            .into_response(),
        None => problem(StatusCode::INTERNAL_SERVER_ERROR, "failed"),
    }
}

async fn events(
    State(server): State<Server>,
    Extension(Session(key)): Extension<Session>,
    Extension(page): Extension<Page>,
    headers: HeaderMap,
) -> Response {
    let last = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok());
    let login = server.login.clone();
    server
        .events
        .stream(key, page, last, move || login.is_alive(&key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> (tempfile::TempDir, Server) {
        let data = tempfile::tempdir().unwrap();
        let auth = crate::auth::AuthState::on_server(data.path(), None);
        let app = crate::manage_services!(
            deas_headless::Builder::new(data.path().to_path_buf()).unwrap(),
            auth
        )
        .build();
        let (login, _) = Login::open(data.path(), Some("a long fixture password".into())).unwrap();
        let approved = Approved::new(data.path(), &[], None).unwrap();
        let shared = Shared::open(data.path()).unwrap();
        let server = Server::new(app, Site::Loopback, login, approved, shared, None);
        (data, server)
    }
    async fn session(server: &Server) -> Key {
        let entry = server
            .login
            .log_in(
                "a long fixture password".into(),
                None,
                [192, 0, 2, 1].into(),
            )
            .await
            .unwrap();
        server.login.session(&entry.session).unwrap()
    }
    async fn call(server: &Server, key: Key, name: &str, body: &str) -> (StatusCode, Value) {
        let response = command(
            State(server.clone()),
            Extension(Session(key)),
            Extension(Page("one".into())),
            Path(name.into()),
            Body::from(body.to_owned()),
        )
        .await;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 64 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn every_host_command_needs_a_recent_password_and_others_do_not() {
        let (_data, server) = server();
        let key = session(&server).await;
        server.login.forget_confirmation();
        let hosts: Vec<_> = commands::names(Class::Host);
        assert!(hosts.contains(&"native_auth_set") && hosts.contains(&"native_backend_start"));
        for name in hosts {
            let (status, body) = call(&server, key, name, "{}").await;
            assert_eq!(
                (status, &body["error"]),
                (StatusCode::FORBIDDEN, &json!("confirm")),
                "{name}"
            );
        }
        assert_eq!(
            call(&server, key, "native_logs", "{\"after\":0}").await.0,
            StatusCode::OK
        );
    }

    /// Reads events until one of that name.
    async fn next_event(stream: &mut axum::body::BodyDataStream, name: &str) -> Value {
        use futures_util::StreamExt;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(10), stream.next());
            let part = next.await.unwrap().unwrap().unwrap();
            let text = String::from_utf8_lossy(&part);
            let Some((_, json)) = text.split_once("data: ") else {
                continue;
            };
            let event: Value = serde_json::from_str(json).unwrap();
            if event["event"] == name {
                return event["payload"].clone();
            }
        }
    }

    #[tokio::test]
    async fn a_save_dialog_is_answered_by_the_page_and_ends_in_a_download() {
        let (_data, server) = server();
        let (mine, other) = (session(&server).await, session(&server).await);
        let stream = server
            .events
            .stream(mine, Page("one".into()), None, || true);
        let mut stream = stream.into_body().into_data_stream();
        let running = {
            let server = server.clone();
            let args = json!({"title": "Save", "name": "a.json", "text": "{}"}).to_string();
            tokio::spawn(async move { call(&server, mine, "native_json_save", &args).await })
        };
        let asked = next_event(&mut stream, "dialog").await;
        assert_eq!(asked["question"]["kind"], "save");
        let reply = |session, body: &'static str| {
            super::super::dialogs::answer(
                State(server.clone()),
                Extension(Session(session)),
                Path(asked["id"].as_str().unwrap().to_owned()),
                axum::body::Bytes::from_static(body.as_bytes()),
            )
        };
        let good = r#"{"download":{"name":"mine.json"}}"#;
        assert_eq!(reply(other, good).await.status(), StatusCode::NOT_FOUND);
        // A refused answer leaves the question open.
        let outside = r#"{"save":{"folder":"/etc","name":"a.json"}}"#;
        assert_eq!(reply(mine, outside).await.status(), StatusCode::FORBIDDEN);
        assert_eq!(reply(mine, good).await.status(), StatusCode::NO_CONTENT);
        assert_eq!(reply(mine, good).await.status(), StatusCode::NOT_FOUND);
        let sent = next_event(&mut stream, "download").await;
        let path = sent["path"].as_str().unwrap();
        assert!(path.ends_with("mine.json"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{}");
        let (status, body) = running.await.unwrap();
        assert_eq!((status, &body["value"]), (StatusCode::OK, &json!(true)));
    }

    #[tokio::test]
    async fn a_saved_agent_key_is_never_shown_and_survives_an_edit() {
        let (data, server) = server();
        let key = session(&server).await;
        let write = |patch: Value| {
            let args = json!({"patch": patch, "confirm": true}).to_string();
            let server = server.clone();
            async move { call(&server, key, "native_agent_settings_write", &args).await }
        };
        let file = data.path().join("deas-agent-settings.json");
        let saved = || std::fs::read_to_string(&file).unwrap();
        let (status, body) = write(json!({"standingKey": "very-secret-fixture"})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!body.to_string().contains("very-secret-fixture"));
        assert!(saved().contains("very-secret-fixture"));
        let (_, body) = call(&server, key, "native_agent_settings_read", "{}").await;
        assert_eq!(body["value"]["standingKey"], secrets::SAVED);
        let (status, _) = write(json!({"standingKey": secrets::SAVED, "port": 9123})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(saved().contains("very-secret-fixture") && saved().contains("9123"));
    }

    #[tokio::test]
    async fn a_slow_command_frees_its_connection_and_is_announced() {
        let (_data, mut server) = server();
        server.wait = Duration::from_millis(1);
        let key = session(&server).await;
        let stream = server.events.stream(key, Page("one".into()), None, || true);
        let mut stream = stream.into_body().into_data_stream();
        // Asks the graphics driver, so it takes longer than a millisecond.
        let (status, body) = call(&server, key, "native_detect_hardware", "{}").await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(
            next_event(&mut stream, "answered").await["call"],
            body["call"]
        );
        let fetch = || {
            call_result(
                State(server.clone()),
                Extension(Session(key)),
                Path(body["call"].as_str().unwrap().to_owned()),
            )
        };
        for _ in 0..2 {
            assert_eq!(fetch().await.status(), StatusCode::OK);
        }
        assert!(server
            .calls
            .lock()
            .unwrap()
            .values()
            .all(|call| call.fetched.is_some()));
    }

    #[tokio::test]
    async fn constant_polling_never_makes_the_server_busy() {
        let (_data, server) = server();
        let key = session(&server).await;
        for _ in 0..MAX_CALLS + 10 {
            let (status, _) = call(&server, key, "native_download_status", "{}").await;
            assert_eq!(status, StatusCode::OK);
        }
        assert!(server.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_slow_answer_is_fetched_later_without_running_again() {
        let (_data, mut server) = server();
        server.wait = Duration::from_millis(50);
        let (mine, other) = (session(&server).await, session(&server).await);
        let (sender, receiver) = tokio::sync::watch::channel(None);
        server.calls.lock().unwrap().insert(
            "id".into(),
            Pending {
                session: mine,
                done: receiver,
                finished: None,
                fetched: None,
            },
        );
        let ask = |key| wait_for(&server, "id".into(), key, server.wait);
        assert_eq!(ask(mine).await.status(), StatusCode::ACCEPTED);
        assert_eq!(ask(other).await.status(), StatusCode::NOT_FOUND);
        sender.send_replace(Some(Ok(json!(7))));
        // An answer lost on the way can be asked for again.
        for _ in 0..2 {
            assert_eq!(ask(mine).await.status(), StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn parts_of_an_answer_reach_only_their_own_session() {
        use futures_util::StreamExt;
        let (_data, server) = server();
        let (mine, other) = (session(&server).await, session(&server).await);
        let mut stream = server
            .events
            .stream(mine, Page("one".into()), None, || true)
            .into_body()
            .into_data_stream();
        assert!(String::from_utf8_lossy(&stream.next().await.unwrap().unwrap()).contains("ready"));
        server
            .events
            .send_one(other, &Page("one".into()), "channel", &json!("not for you"));
        // Another tab of the same person.
        server
            .events
            .send_one(mine, &Page("two".into()), "channel", &json!("not here"));
        server.events.send_one(
            mine,
            &Page("one".into()),
            "channel",
            &json!("for you\nonly"),
        );
        let part = stream.next().await.unwrap().unwrap();
        let part = String::from_utf8_lossy(&part);
        let want = "data: {\"event\":\"channel\",\"payload\":\"for you\\nonly\"}\n\n";
        assert!(part.starts_with("id: ") && part.ends_with(want), "{part}");
    }
}
