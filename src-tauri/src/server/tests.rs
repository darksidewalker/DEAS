use super::{
    http::{Peer, Server},
    login::Login,
    paths::Approved,
    setup::Site,
    shared::Shared,
};
use axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderValue, Method, StatusCode},
    response::Response,
    Router,
};
use serde_json::Value;
use tower_service::Service;

const PASSWORD: &str = "a long fixture password";
const LOGIN_FORM: &str = "password=a+long+fixture+password";
const LOOPBACK_HOST: &str = "localhost:8791";
const LOOPBACK_ORIGIN: &str = "http://localhost:8791";
const PUBLIC_HOST: &str = "deas.example.com";
const PUBLIC_ORIGIN: &str = "https://deas.example.com";

fn server(site: Site) -> (tempfile::TempDir, Router) {
    let data = tempfile::tempdir().unwrap();
    let auth = crate::auth::AuthState::on_server(data.path(), None);
    let app = crate::manage_services!(
        deas_headless::Builder::new(data.path().to_path_buf()).unwrap(),
        auth
    )
    .build();
    let (login, _) = Login::open(data.path(), Some(PASSWORD.into())).unwrap();
    let router = Server::new(
        app,
        site,
        login,
        Approved::new(data.path(), &[], None).unwrap(),
        Shared::open(data.path()).unwrap(),
        None,
    )
    .router()
    .layer(axum::Extension(Peer([192, 0, 2, 1].into())));
    (data, router)
}

fn request(
    method: Method,
    path: &str,
    host: &str,
    origin: Option<&str>,
    cookie: Option<(&str, &str)>,
    body: &[u8],
) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host);
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some((name, value)) = cookie {
        builder = builder.header(header::COOKIE, format!("{name}={value}"));
    }
    builder.body(Body::from(body.to_vec())).unwrap()
}

async fn send(router: &Router, request: Request) -> Response {
    router.clone().call(request).await.unwrap()
}

async fn body_of(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 64 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn set_cookies(response: &Response) -> Vec<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .map(String::from)
        .collect()
}

fn raw_cookie(response: &Response, name: &str) -> String {
    set_cookies(response)
        .into_iter()
        .find(|cookie| cookie.starts_with(&format!("{name}=")))
        .expect("the answer sets the cookie")
}

fn cookie_of(response: &Response, name: &str) -> String {
    let cookie = raw_cookie(response, name);
    cookie.split(';').next().unwrap()[name.len() + 1..].to_owned()
}

async fn login(router: &Router, host: &str, origin: &str, name: &str) -> String {
    let response = send(
        router,
        request(
            Method::POST,
            "/login",
            host,
            Some(origin),
            None,
            LOGIN_FORM.as_bytes(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers().get(header::LOCATION).unwrap(), "/");
    cookie_of(&response, name)
}

async fn loopback_session(router: &Router) -> String {
    login(router, LOOPBACK_HOST, LOOPBACK_ORIGIN, "deas-local").await
}

#[tokio::test]
async fn without_a_session_the_api_is_closed_and_the_public_pages_open() {
    let (_data, router) = server(Site::Loopback);
    for request in [
        request(Method::GET, "/api/session", LOOPBACK_HOST, None, None, b""),
        request(Method::GET, "/api/events", LOOPBACK_HOST, None, None, b""),
        request(
            Method::POST,
            "/api/command/native_logs",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"{}",
        ),
        request(
            Method::POST,
            "/api/confirm",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"{}",
        ),
        request(
            Method::POST,
            "/api/logout-all",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"",
        ),
        request(Method::GET, "/not-there", LOOPBACK_HOST, None, None, b""),
    ] {
        let response = send(&router, request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let home = send(
        &router,
        request(Method::GET, "/", LOOPBACK_HOST, None, None, b""),
    )
    .await;
    assert_eq!(home.status(), StatusCode::SEE_OTHER);
    assert_eq!(home.headers().get(header::LOCATION).unwrap(), "/login");
    for path in ["/health", "/login", "/login.css"] {
        let response = send(
            &router,
            request(Method::GET, path, LOOPBACK_HOST, None, None, b""),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn a_made_up_cookie_is_not_a_session() {
    let (_data, router) = server(Site::Loopback);
    let response = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", "made-up")),
            b"",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn foreign_and_duplicated_hosts_are_misdirected() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    for host in ["evil.example", "localhost:8791.evil.example"] {
        let response = send(
            &router,
            request(Method::GET, "/health", host, None, None, b""),
        )
        .await;
        assert_eq!(response.status(), StatusCode::MISDIRECTED_REQUEST, "{host}");
    }
    let missing = Request::builder()
        .method(Method::GET)
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&router, missing).await.status(),
        StatusCode::MISDIRECTED_REQUEST
    );
    let mut doubled = request(
        Method::GET,
        "/api/session",
        LOOPBACK_HOST,
        None,
        Some(("deas-local", &cookie)),
        b"",
    );
    doubled
        .headers_mut()
        .append(header::HOST, HeaderValue::from_static("evil.example"));
    assert_eq!(
        send(&router, doubled).await.status(),
        StatusCode::MISDIRECTED_REQUEST
    );
}

#[tokio::test]
async fn every_changing_word_carries_the_right_origin() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    for origin in [None, Some("null"), Some("https://evil.example")] {
        let response = send(
            &router,
            request(
                Method::POST,
                "/login",
                LOOPBACK_HOST,
                origin,
                None,
                LOGIN_FORM.as_bytes(),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let mut doubled = request(
        Method::POST,
        "/login",
        LOOPBACK_HOST,
        None,
        None,
        LOGIN_FORM.as_bytes(),
    );
    doubled
        .headers_mut()
        .append(header::ORIGIN, HeaderValue::from_static(LOOPBACK_ORIGIN));
    doubled
        .headers_mut()
        .append(header::ORIGIN, HeaderValue::from_static(LOOPBACK_ORIGIN));
    assert_eq!(send(&router, doubled).await.status(), StatusCode::FORBIDDEN);
    for origin in [None, Some("null"), Some("https://evil.example")] {
        let response = send(
            &router,
            request(
                Method::POST,
                "/api/command/native_logs",
                LOOPBACK_HOST,
                origin,
                Some(("deas-local", &cookie)),
                b"{}",
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let mut doubled = request(
        Method::POST,
        "/api/command/native_logs",
        LOOPBACK_HOST,
        None,
        Some(("deas-local", &cookie)),
        b"{}",
    );
    doubled
        .headers_mut()
        .append(header::ORIGIN, HeaderValue::from_static(LOOPBACK_ORIGIN));
    doubled
        .headers_mut()
        .append(header::ORIGIN, HeaderValue::from_static(LOOPBACK_ORIGIN));
    assert_eq!(send(&router, doubled).await.status(), StatusCode::FORBIDDEN);
    let foreign = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            Some("http://localhost:9000"),
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn public_session_cookie_is_host_bound_and_answers_hsts() {
    let (_data, router) = server(Site::Public {
        origin: PUBLIC_ORIGIN.into(),
        host: PUBLIC_HOST.into(),
    });
    let response = send(
        &router,
        request(
            Method::POST,
            "/login",
            PUBLIC_HOST,
            Some(PUBLIC_ORIGIN),
            None,
            LOGIN_FORM.as_bytes(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let session = set_cookies(&response)
        .into_iter()
        .find(|cookie| cookie.starts_with("__Host-deas="))
        .expect("the session cookie");
    let attributes: Vec<&str> = session.split(';').map(str::trim).collect();
    assert!(attributes.contains(&"Secure"));
    assert!(attributes.contains(&"HttpOnly"));
    assert!(attributes.contains(&"SameSite=Strict"));
    assert!(attributes.contains(&"Path=/"));
    assert!(!attributes
        .iter()
        .any(|attribute| attribute.starts_with("Domain")));
    assert!(response
        .headers()
        .contains_key(header::STRICT_TRANSPORT_SECURITY));
}

#[tokio::test]
async fn loopback_session_cookie_skips_secure_and_hsts() {
    let (_data, router) = server(Site::Loopback);
    let response = send(
        &router,
        request(
            Method::POST,
            "/login",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            LOGIN_FORM.as_bytes(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let session = raw_cookie(&response, "deas-local");
    let attributes: Vec<&str> = session.split(';').map(str::trim).collect();
    assert!(attributes.contains(&"HttpOnly"));
    assert!(attributes.contains(&"SameSite=Strict"));
    assert!(!attributes.contains(&"Secure"));
    assert!(!response
        .headers()
        .contains_key(header::STRICT_TRANSPORT_SECURITY));
}

#[tokio::test]
async fn every_answer_carries_the_security_headers() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let answers = [
        (
            send(
                &router,
                request(Method::GET, "/health", LOOPBACK_HOST, None, None, b""),
            )
            .await,
            StatusCode::OK,
        ),
        (
            send(
                &router,
                request(Method::GET, "/api/session", LOOPBACK_HOST, None, None, b""),
            )
            .await,
            StatusCode::UNAUTHORIZED,
        ),
        (
            send(
                &router,
                request(
                    Method::POST,
                    "/login",
                    LOOPBACK_HOST,
                    None,
                    None,
                    b"password=x",
                ),
            )
            .await,
            StatusCode::FORBIDDEN,
        ),
        (
            send(
                &router,
                request(
                    Method::GET,
                    "/not-there",
                    LOOPBACK_HOST,
                    None,
                    Some(("deas-local", &cookie)),
                    b"",
                ),
            )
            .await,
            StatusCode::NOT_FOUND,
        ),
        (
            send(
                &router,
                request(Method::GET, "/health", "evil.example", None, None, b""),
            )
            .await,
            StatusCode::MISDIRECTED_REQUEST,
        ),
    ];
    for (response, status) in answers {
        assert_eq!(response.status(), status);
        let headers = response.headers();
        assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
        assert_eq!(
            headers.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );
        assert_eq!(headers.get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
        assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
        assert!(!headers.contains_key("access-control-allow-origin"));
    }
}

#[tokio::test]
async fn guessing_slows_the_peer_and_forwarded_headers_do_not_help() {
    let (_data, router) = server(Site::Loopback);
    let first = send(
        &router,
        request(
            Method::POST,
            "/login",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"password=wrong",
        ),
    )
    .await;
    assert_eq!(first.status(), StatusCode::UNAUTHORIZED);
    assert!(first.headers().get(header::SET_COOKIE).is_none());
    for _ in 1..6 {
        let response = send(
            &router,
            request(
                Method::POST,
                "/login",
                LOOPBACK_HOST,
                Some(LOOPBACK_ORIGIN),
                None,
                b"password=wrong",
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = send(
        &router,
        request(
            Method::POST,
            "/login",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            LOGIN_FORM.as_bytes(),
        ),
    )
    .await;
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked.headers().contains_key(header::RETRY_AFTER));
    let mut forwarding = request(
        Method::POST,
        "/login",
        LOOPBACK_HOST,
        Some(LOOPBACK_ORIGIN),
        None,
        LOGIN_FORM.as_bytes(),
    );
    forwarding
        .headers_mut()
        .insert("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));
    assert_eq!(
        send(&router, forwarding).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn logout_ends_one_session_and_logout_all_ends_the_rest() {
    let (_data, router) = server(Site::Loopback);
    let first = loopback_session(&router).await;
    let second = loopback_session(&router).await;
    let out = send(
        &router,
        request(
            Method::POST,
            "/api/logout",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &first)),
            b"",
        ),
    )
    .await;
    assert_eq!(out.status(), StatusCode::NO_CONTENT);
    let after = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &first)),
            b"",
        ),
    )
    .await;
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    let alive = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &second)),
            b"",
        ),
    )
    .await;
    assert_eq!(alive.status(), StatusCode::OK);
    let all = send(
        &router,
        request(
            Method::POST,
            "/api/logout-all",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &second)),
            b"",
        ),
    )
    .await;
    assert_eq!(all.status(), StatusCode::NO_CONTENT);
    let ended = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &second)),
            b"",
        ),
    )
    .await;
    assert_eq!(ended.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_command_table_names_unknown_and_refused_commands() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    for name in ["native_not_there", "lib::run"] {
        let response = send(
            &router,
            request(
                Method::POST,
                &format!("/api/command/{name}"),
                LOOPBACK_HOST,
                Some(LOOPBACK_ORIGIN),
                Some(("deas-local", &cookie)),
                b"{}",
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{name}");
        assert_eq!(body_of(response).await["error"], "unknownCommand");
    }
    for (name, reason) in [
        ("native_media_reveal", "desktopOnly"),
        ("native_download_import_catalog", "addressNotChecked"),
        ("native_agent_guard_write", "hostCommands"),
    ] {
        let response = send(
            &router,
            request(
                Method::POST,
                &format!("/api/command/{name}"),
                LOOPBACK_HOST,
                Some(LOOPBACK_ORIGIN),
                Some(("deas-local", &cookie)),
                b"{}",
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{name}");
        let body = body_of(response).await;
        assert_eq!(body["error"], "refused");
        assert_eq!(body["reason"], reason, "{name}");
    }
}

#[tokio::test]
async fn native_logs_reads_the_arguments_from_the_body() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let read = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_logs",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"after":0}"#,
        ),
    )
    .await;
    assert_eq!(read.status(), StatusCode::OK);
    assert!(body_of(read).await["value"].is_array());
    let list = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_logs",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            b"[]",
        ),
    )
    .await;
    assert_eq!(list.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_of(list).await["error"], "arguments");
    let wrong = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_logs",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"after":"x"}"#,
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_of(wrong).await["error"], "command");
}

#[tokio::test]
async fn arguments_naming_somewhere_else_are_refused() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let settings = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_settings_read",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"root":"/etc"}"#,
        ),
    )
    .await;
    assert_eq!(settings.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_of(settings).await["error"], "environment");
    let backend = send(
        &router,
        request(
            Method::POST,
            "/api/command/inspect_backend",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"baseUrl":"http://169.254.169.254/"}"#,
        ),
    )
    .await;
    assert_eq!(backend.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_of(backend).await["error"], "backend");
}

#[tokio::test]
async fn a_repeated_password_entry_is_checked() {
    let (_data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let wrong = send(
        &router,
        request(
            Method::POST,
            "/api/confirm",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"password":"wrong"}"#,
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_of(wrong).await["error"], "password");
    let right = send(
        &router,
        request(
            Method::POST,
            "/api/confirm",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"password":"a long fixture password"}"#,
        ),
    )
    .await;
    assert_eq!(right.status(), StatusCode::NO_CONTENT);
    let session = send(
        &router,
        request(
            Method::GET,
            "/api/session",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(session.status(), StatusCode::OK);
    assert_eq!(body_of(session).await["confirmed"], true);
}

#[tokio::test]
async fn an_answer_given_at_once_is_not_kept() {
    let (_data, router) = server(Site::Loopback);
    let first = loopback_session(&router).await;
    let second = loopback_session(&router).await;
    let started = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_logs",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &first)),
            br#"{"after":0}"#,
        ),
    )
    .await;
    assert_eq!(started.status(), StatusCode::OK);
    let id = body_of(started).await["call"].as_str().unwrap().to_owned();
    let own = send(
        &router,
        request(
            Method::POST,
            &format!("/api/call/{id}"),
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &first)),
            b"",
        ),
    )
    .await;
    assert_eq!(own.status(), StatusCode::NOT_FOUND);
    let foreign = send(
        &router,
        request(
            Method::POST,
            &format!("/api/call/{id}"),
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &second)),
            b"",
        ),
    )
    .await;
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_of(foreign).await["error"], "call");
}

#[tokio::test]
async fn a_login_body_over_the_limit_is_too_large() {
    let (_data, router) = server(Site::Loopback);
    let response = send(
        &router,
        request(
            Method::POST,
            "/login",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            &vec![b'x'; 8 * 1024 + 1],
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

/// The percent-encoded query for `/api/file` naming `path`.
fn file_query(path: &str) -> String {
    let url = reqwest::Url::parse_with_params("http://x/api/file", &[("path", path)]).unwrap();
    format!("{}?{}", url.path(), url.query().unwrap())
}

#[tokio::test]
async fn the_file_routes_need_a_session() {
    let (_data, router) = server(Site::Loopback);
    for request in [
        request(
            Method::GET,
            &file_query("/etc/passwd"),
            LOOPBACK_HOST,
            None,
            None,
            b"",
        ),
        request(
            Method::POST,
            "/api/upload/a.png",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"x",
        ),
        request(
            Method::POST,
            "/api/folders",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            None,
            b"{}",
        ),
    ] {
        let response = send(&router, request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn an_upload_stores_the_body_and_reads_back() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let uploads = std::fs::canonicalize(data.path().join("uploads")).unwrap();
    let uploaded = send(
        &router,
        request(
            Method::POST,
            "/api/upload/My%20clip.PNG",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            b"0123456789",
        ),
    )
    .await;
    assert_eq!(uploaded.status(), StatusCode::OK);
    let answer = body_of(uploaded).await;
    assert_eq!(answer["size"], 10);
    let path = answer["path"].as_str().unwrap();
    let stored = std::path::Path::new(path);
    assert!(stored.starts_with(&uploads), "{path}");
    assert_eq!(stored.file_name().unwrap(), "My clip.png");
    assert_eq!(std::fs::read(stored).unwrap(), b"0123456789");
    let viewed = send(
        &router,
        request(
            Method::GET,
            &file_query(path),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(viewed.status(), StatusCode::OK);
    let headers = viewed.headers();
    assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert_eq!(headers.get(header::CONTENT_LENGTH).unwrap(), "10");
    assert_eq!(headers.get(header::ACCEPT_RANGES).unwrap(), "bytes");
    let bytes = axum::body::to_bytes(viewed.into_body(), 64 << 20)
        .await
        .unwrap();
    assert_eq!(&bytes[..], b"0123456789");
}

#[tokio::test]
async fn a_large_file_arrives_in_parts_and_only_in_order() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let part = |query: String, body: &'static [u8]| {
        send(
            &router,
            request(
                Method::POST,
                &format!("/api/upload/a.bin{query}"),
                LOOPBACK_HOST,
                Some(LOOPBACK_ORIGIN),
                Some(("deas-local", &cookie)),
                body,
            ),
        )
    };
    let first = part(String::new(), b"0123").await;
    assert_eq!(first.status(), StatusCode::OK);
    let first = body_of(first).await;
    let to = first["to"].as_str().unwrap();
    let next = part(format!("?to={to}&at=4"), b"4567").await;
    assert_eq!(body_of(next).await["size"], 8);
    // Sent twice, too far ahead, or into something that is no upload.
    for bad in [format!("?to={to}&at=4"), format!("?to={to}&at=9")] {
        assert_eq!(part(bad, b"x").await.status(), StatusCode::CONFLICT);
    }
    let unknown = "?to=00000000-0000-4000-8000-000000000000&at=0".to_owned();
    assert_eq!(part(unknown, b"x").await.status(), StatusCode::CONFLICT);
    for bad in ["?at=4", "?to=../../x&at=0", "?to=x"] {
        assert_eq!(
            part(bad.into(), b"x").await.status(),
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let path = first["path"].as_str().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"01234567");
    assert!(data.path().join("server-login.json").exists());
}

#[tokio::test]
async fn an_upload_without_an_origin_is_refused() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let uploads = std::fs::canonicalize(data.path().join("uploads")).unwrap();
    let refused = send(
        &router,
        request(
            Method::POST,
            "/api/upload/a.png",
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"0123456789",
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(std::fs::read_dir(uploads).unwrap().next().is_none());
}

#[tokio::test]
async fn an_upload_name_cannot_leave_the_uploads_folder() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let uploads = std::fs::canonicalize(data.path().join("uploads")).unwrap();
    let uploaded = send(
        &router,
        request(
            Method::POST,
            "/api/upload/..%2F..%2Fevil.sh",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            b"x",
        ),
    )
    .await;
    assert_eq!(uploaded.status(), StatusCode::OK);
    let answer = body_of(uploaded).await;
    let path = answer["path"].as_str().unwrap();
    assert!(std::path::Path::new(path).starts_with(&uploads), "{path}");
    assert!(!data.path().join("evil.sh").exists());
}

#[tokio::test]
async fn a_range_cuts_a_file_and_a_bad_range_is_refused() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let cache = std::fs::canonicalize(data.path().join("cache")).unwrap();
    std::fs::write(cache.join("ranged.bin"), b"0123456789").unwrap();
    let path = cache.join("ranged.bin");
    let asked = |range: &str| {
        let mut request = request(
            Method::GET,
            &file_query(path.to_str().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        );
        request
            .headers_mut()
            .insert(header::RANGE, HeaderValue::from_str(range).unwrap());
        request
    };
    let part = send(&router, asked("bytes=2-4")).await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 2-4/10"
    );
    assert_eq!(part.headers().get(header::CONTENT_LENGTH).unwrap(), "3");
    let bytes = axum::body::to_bytes(part.into_body(), 64 << 20)
        .await
        .unwrap();
    assert_eq!(&bytes[..], b"234");
    let tail = send(&router, asked("bytes=-3")).await;
    assert_eq!(tail.status(), StatusCode::PARTIAL_CONTENT);
    let bytes = axum::body::to_bytes(tail.into_body(), 64 << 20)
        .await
        .unwrap();
    assert_eq!(&bytes[..], b"789");
    let beyond = send(&router, asked("bytes=20-")).await;
    assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        beyond.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes */10"
    );
}

#[tokio::test]
async fn active_content_is_only_downloaded() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let cache = std::fs::canonicalize(data.path().join("cache")).unwrap();
    for name in ["a.svg", "a.html", "a.png"] {
        std::fs::write(cache.join(name), b"x").unwrap();
    }
    for name in ["a.svg", "a.html"] {
        let path = cache.join(name);
        let answer = send(
            &router,
            request(
                Method::GET,
                &file_query(path.to_str().unwrap()),
                LOOPBACK_HOST,
                None,
                Some(("deas-local", &cookie)),
                b"",
            ),
        )
        .await;
        assert_eq!(answer.status(), StatusCode::OK, "{name}");
        assert_eq!(
            answer.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/octet-stream"
        );
        assert!(
            answer
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("attachment"),
            "{name}"
        );
    }
    let png = cache.join("a.png");
    let shown = send(
        &router,
        request(
            Method::GET,
            &file_query(png.to_str().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(shown.status(), StatusCode::OK);
    assert_eq!(
        shown.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    assert!(shown.headers().get(header::CONTENT_DISPOSITION).is_none());
    let url = reqwest::Url::parse_with_params(
        "http://x/api/file",
        &[("path", png.to_str().unwrap()), ("download", "true")],
    )
    .unwrap();
    let forced = send(
        &router,
        request(
            Method::GET,
            &format!("{}?{}", url.path(), url.query().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(forced.status(), StatusCode::OK);
    assert_eq!(
        forced.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/octet-stream"
    );
    assert!(forced
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("attachment"));
}

#[tokio::test]
async fn only_approved_files_are_viewable() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let data = std::fs::canonicalize(data.path()).unwrap();
    let cache = data.join("cache");
    for path in [
        data.join("server-login.json").to_str().unwrap().to_owned(),
        "/etc/passwd".to_owned(),
        cache
            .join("../server-login.json")
            .to_str()
            .unwrap()
            .to_owned(),
        "server-login.json".to_owned(),
    ] {
        let refused = send(
            &router,
            request(
                Method::GET,
                &file_query(&path),
                LOOPBACK_HOST,
                None,
                Some(("deas-local", &cookie)),
                b"",
            ),
        )
        .await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
        assert_eq!(body_of(refused).await["error"], "path", "{path}");
    }
    let missing = cache.join("no-such-file.png");
    let gone = send(
        &router,
        request(
            Method::GET,
            &file_query(missing.to_str().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_of(gone).await["error"], "file");
    let folder = send(
        &router,
        request(
            Method::GET,
            &file_query(cache.to_str().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(folder.status(), StatusCode::NOT_FOUND);
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_out_of_the_approved_folder_is_refused() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let data = std::fs::canonicalize(data.path()).unwrap();
    std::os::unix::fs::symlink(data.join("server-login.json"), data.join("cache/link.png"))
        .unwrap();
    let refused = send(
        &router,
        request(
            Method::GET,
            &file_query(data.join("cache/link.png").to_str().unwrap()),
            LOOPBACK_HOST,
            None,
            Some(("deas-local", &cookie)),
            b"",
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_of(refused).await["error"], "path");
}

#[tokio::test]
async fn the_folder_list_reports_approved_places() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let data = std::fs::canonicalize(data.path()).unwrap();
    let post = |body: &str| {
        request(
            Method::POST,
            "/api/folders",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            body.as_bytes(),
        )
    };
    let bare = send(&router, post("{}")).await;
    assert_eq!(bare.status(), StatusCode::OK);
    let bare = body_of(bare).await;
    assert!(bare["folders"].is_array());
    assert!(bare["environments"]
        .as_str()
        .unwrap()
        .ends_with("environments"));
    let cache = data.join("cache");
    std::fs::create_dir(cache.join("b")).unwrap();
    std::fs::write(cache.join("a.png"), b"x").unwrap();
    let listed = send(
        &router,
        post(&format!(r#"{{"path":"{}"}}"#, cache.display())),
    )
    .await;
    assert_eq!(listed.status(), StatusCode::OK);
    let listed = body_of(listed).await;
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["name"], "b");
    assert_eq!(entries[0]["folder"], true);
    assert_eq!(entries[1]["name"], "a.png");
    assert_eq!(entries[1]["folder"], false);
    for outside in ["/etc", data.to_str().unwrap()] {
        let refused = send(&router, post(&format!(r#"{{"path":"{}"}}"#, outside))).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{outside}");
        assert_eq!(body_of(refused).await["error"], "path", "{outside}");
    }
    let wrong = send(&router, post(r#"{"other":1}"#)).await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn commands_check_their_paths() {
    let (data, router) = server(Site::Loopback);
    let cookie = loopback_session(&router).await;
    let cache = std::fs::canonicalize(data.path().join("cache")).unwrap();
    std::fs::write(cache.join("a.png"), b"x").unwrap();
    let refused = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_media_metadata",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            br#"{"path":"/etc/passwd"}"#,
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_of(refused).await["error"], "path");
    let present = send(
        &router,
        request(
            Method::POST,
            "/api/command/native_files_present",
            LOOPBACK_HOST,
            Some(LOOPBACK_ORIGIN),
            Some(("deas-local", &cookie)),
            format!(r#"{{"paths":["{}"]}}"#, cache.join("a.png").display()).as_bytes(),
        ),
    )
    .await;
    assert_eq!(present.status(), StatusCode::OK);
    assert_eq!(body_of(present).await["value"], serde_json::json!([true]));
}
