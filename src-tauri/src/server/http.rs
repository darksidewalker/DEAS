//! The network side of the server: every request passes `guard` before anything reads it.
use super::{
    commands::{self, Class},
    events::Events,
    files,
    login::{Key, Login, Refusal},
    paths::{root_is_environment, Approved},
    setup::Site,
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

/// Proxies end a request after about 100 seconds; an answer that takes longer is fetched later.
const WAIT: Duration = Duration::from_secs(25);
/// How long an answer nobody fetched is kept.
const KEEP: Duration = Duration::from_secs(10 * 60);
const MAX_CALLS: usize = 128;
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
}

#[derive(Clone)]
pub struct Server {
    pub app: AppHandle,
    pub site: Site,
    pub login: Login,
    pub events: Events,
    pub approved: Approved,
    calls: Arc<Mutex<HashMap<String, Pending>>>,
    wait: Duration,
}

#[derive(Clone, Copy)]
struct Session(Key);

impl Server {
    pub fn new(app: AppHandle, site: Site, login: Login, approved: Approved) -> Self {
        let events = Events::new();
        let all = events.clone();
        app.on_event(move |name, payload| all.send_all(name, payload));
        Self {
            app,
            site,
            login,
            events,
            approved,
            calls: Arc::default(),
            wait: WAIT,
        }
    }
    pub fn router(self) -> Router {
        Router::new()
            .route("/health", get(|| async { "ok" }))
            .route("/login", get(login_page).post(log_in))
            .route("/login.css", get(login_style))
            .route("/", get(home))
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
            .fallback(|| async { problem(StatusCode::NOT_FOUND, "notFound") })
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
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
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

/// Host, then Origin, then session. No route decides about these itself.
fn admit(server: &Server, request: &mut Request) -> Result<(), Box<Response>> {
    let headers = request.headers();
    let host = text_header(headers, &header::HOST).unwrap_or_default();
    if !server.site.host_allowed(host) {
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
            request.extensions_mut().insert(Session(key));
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
async fn home() -> Response {
    page(
        StatusCode::OK,
        "<p>The server is running and you are logged in. The browser interface is not part of this version yet.</p>",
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
    own_places(&engine, command, args)?;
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
    engine: &crate::install::Engine,
    command: &str,
    args: &Map<String, Value>,
) -> Result<(), &'static str> {
    let root = args
        .get("root")
        .filter(|root| !root.is_null() && root_is_environment(command));
    if let Some(root) = root {
        let own = engine.environment_root().map_err(|_| "environment")?;
        if root
            .as_str()
            .is_none_or(|root| std::path::Path::new(root) != own)
        {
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
    let args = match serde_json::from_slice::<Value>(if bytes.is_empty() { b"{}" } else { &bytes })
    {
        Ok(Value::Object(args)) => args,
        _ => return problem(StatusCode::BAD_REQUEST, "arguments"),
    };
    if let Err(word) = arguments_belong_here(&server, command.name, &args).await {
        log(&format!("WARN server refused {}: {word}", command.name));
        return problem(StatusCode::FORBIDDEN, word);
    }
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
        });
        if calls.len() >= MAX_CALLS {
            return problem(StatusCode::SERVICE_UNAVAILABLE, "busy");
        }
        calls.insert(
            id.clone(),
            Pending {
                session: key,
                done: receiver,
                finished: None,
            },
        );
    }
    if command.class == Class::Host {
        log(&format!("INFO: server host control: {}", command.name));
    }
    let events = server.events.clone();
    let reply = run(Call {
        app: server.app.clone(),
        args,
        parts: Arc::new(move |channel, part| {
            events.send_one(key, "channel", &json!({ "id": channel, "part": part }));
            Ok(())
        }),
    });
    // On its own, as in the desktop app: a lost connection never stops a started command.
    let work = tokio::spawn(reply);
    tokio::spawn(async move {
        let result = work
            .await
            .unwrap_or_else(|_| Err("The command stopped unexpectedly".into()));
        sender.send_replace(Some(result));
    });
    wait_for(&server, id, key).await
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
    wait_for(&server, id, key).await
}

/// 200 with the value, 422 with the command's own error, or 202 with the id to ask again. An
/// answer stays for a while, so one lost on the way can be asked for once more; the command
/// itself never runs twice.
async fn wait_for(server: &Server, id: String, key: Key) -> Response {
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
    let outcome = tokio::time::timeout(server.wait, receiver.wait_for(Option::is_some)).await;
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
) -> Response {
    let login = server.login.clone();
    server.events.stream(key, move || login.is_alive(&key))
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
        (data, Server::new(app, Site::Loopback, login, approved))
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
            },
        );
        let ask = |key| wait_for(&server, "id".into(), key);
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
            .stream(mine, || true)
            .into_body()
            .into_data_stream();
        assert!(String::from_utf8_lossy(&stream.next().await.unwrap().unwrap()).contains("ready"));
        server
            .events
            .send_one(other, "channel", &json!("not for you"));
        server
            .events
            .send_one(mine, "channel", &json!("for you\nonly"));
        let part = stream.next().await.unwrap().unwrap();
        assert_eq!(
            &part[..],
            b"data: {\"event\":\"channel\",\"payload\":\"for you\\nonly\"}\n\n"
        );
    }
}
