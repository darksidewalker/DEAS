use super::{
    http::{Peer, Server},
    login::Login,
    setup::Site,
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
    let router = Server::new(app, site, login)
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
        ("native_media_list", "pathsNotConfined"),
        ("native_pick_directory", "desktopOnly"),
        ("native_llm_read", "containsSecret"),
        ("native_download_browse", "addressNotChecked"),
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
async fn a_call_id_belongs_to_one_session() {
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
    assert_eq!(own.status(), StatusCode::OK);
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
