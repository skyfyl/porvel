use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::net::SocketAddr;
use sub_proxy_server::config::{AppConfig, CookieSecureMode};
use sub_proxy_server::{build_app, build_external_router, start_embedded_server};
use tempfile::TempDir;
use tower::ServiceExt;

async fn json_request(
    app: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let req = if let Some(b) = body {
        builder
            .header("Content-Type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let resp_headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }));
    (status, resp_headers, val)
}

#[tokio::test]
async fn test_setup_wizard_fresh_flow_and_lockout() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19601);
    cfg.initial_admin_password = None; // Fresh interactive deploy!
    cfg.public_host = Some("gw.porvel.test".to_string());
    cfg.detected_lan_ip = "gw.porvel.test".to_string();

    let (app, state) = build_app(cfg.clone(), false).await.unwrap();

    // Fresh proxy credentials must use `pv_` prefix and Porvel credentials header
    let (pu, _) = state.auth.proxy_credentials();
    assert!(pu.starts_with("pv_"), "expected pv_ prefix, got {}", pu);
    let creds_txt = std::fs::read_to_string(&cfg.admin_creds_path).unwrap();
    assert!(creds_txt.contains("Porvel"));
    assert!(!creds_txt.contains("Sub-Proxy"));

    // 1. GET /api/v1/auth/setup-status -> needs_setup = true
    let (st, _, status_body) = json_request(&app, Method::GET, "/api/v1/auth/setup-status", &[], None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(status_body["data"]["needs_setup"], json!(true));
    assert_eq!(status_body["data"]["brand"], json!("Porvel"));
    assert_eq!(status_body["data"]["public_host"], json!("gw.porvel.test"));
    assert!(status_body["data"]["version"].as_str().is_some());

    // 2. Weak password rejected with 400
    let (st_weak, _, weak_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/setup",
        &[],
        Some(json!({ "username": "rootadmin", "password": "short" })),
    )
    .await;
    assert_eq!(st_weak, StatusCode::BAD_REQUEST);
    assert_eq!(weak_body["error"]["code"], json!("WEAK_PASSWORD"));

    // 3. Complete setup with X-Forwarded-Proto: https -> Secure cookies issued
    let (st_ok, setup_headers, setup_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/setup",
        &[("X-Forwarded-Proto", "https")],
        Some(json!({ "username": "porvel_admin", "password": "SuperSecurePassword123!" })),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(setup_body["data"]["username"], json!("porvel_admin"));
    let csrf_token = setup_body["data"]["csrf_token"].as_str().unwrap().to_string();

    let set_cookies: Vec<String> = setup_headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    let session_cookie_full = set_cookies
        .iter()
        .find(|c| c.starts_with("porvel_session="))
        .expect("missing porvel_session cookie");
    let csrf_cookie_full = set_cookies
        .iter()
        .find(|c| c.starts_with("porvel_csrf="))
        .expect("missing porvel_csrf cookie");
    assert!(session_cookie_full.contains("HttpOnly"));
    assert!(session_cookie_full.contains("Secure"));
    assert!(csrf_cookie_full.contains("Secure"));

    // 4. Immediately authenticated via returned porvel_session cookie
    let session_kv = session_cookie_full.split(';').next().unwrap();
    let (st_me, _, me_body) = json_request(
        &app,
        Method::GET,
        "/api/v1/auth/me",
        &[("Cookie", session_kv)],
        None,
    )
    .await;
    assert_eq!(st_me, StatusCode::OK);
    assert_eq!(me_body["data"]["username"], json!("porvel_admin"));

    // 5. Legacy sub_proxy_session cookie name is ALSO accepted for backward compatibility
    let token_val = session_kv.strip_prefix("porvel_session=").unwrap();
    let legacy_cookie = format!("sub_proxy_session={}", token_val);
    let (st_legacy, _, legacy_me) = json_request(
        &app,
        Method::GET,
        "/api/v1/auth/me",
        &[("Cookie", &legacy_cookie)],
        None,
    )
    .await;
    assert_eq!(st_legacy, StatusCode::OK);
    assert_eq!(legacy_me["data"]["username"], json!("porvel_admin"));

    // 6. POST with cookie + X-CSRF-Token works
    let (st_preview, _, _) = json_request(
        &app,
        Method::POST,
        "/api/v1/subscriptions/parse-static-preview",
        &[("Cookie", session_kv), ("X-CSRF-Token", &csrf_token)],
        Some(json!({ "content": "1.2.3.4:8080", "default_protocol": "http" })),
    )
    .await;
    assert_eq!(st_preview, StatusCode::OK);

    // 7. Second setup attempt MUST return 403 SETUP_ALREADY_COMPLETED
    let (st_dup, _, dup_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/setup",
        &[],
        Some(json!({ "username": "attacker", "password": "AnotherPassword123!" })),
    )
    .await;
    assert_eq!(st_dup, StatusCode::FORBIDDEN);
    assert_eq!(dup_body["error"]["code"], json!("SETUP_ALREADY_COMPLETED"));

    // 8. setup-status now reports needs_setup = false
    let (st_after, _, after_body) = json_request(&app, Method::GET, "/api/v1/auth/setup-status", &[], None).await;
    assert_eq!(st_after, StatusCode::OK);
    assert_eq!(after_body["data"]["needs_setup"], json!(false));
}

#[tokio::test]
async fn test_legacy_secrets_json_defaults_setup_completed_true() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19602);
    cfg.initial_admin_password = None;
    cfg.ensure_dirs().unwrap();

    // Write legacy secrets.json WITHOUT `setup_completed` field and with `sp_` username
    let legacy_secrets = json!({
        "admin_username": "admin",
        "admin_password_salt": "legacy_salt_123456789012",
        "admin_password_hash": "deadbeef",
        "mihomo_secret": "legacy_mihomo_secret",
        "proxy_username": "sp_legacy01",
        "proxy_password": "legacy_proxy_password",
        "session_signing_key": "legacy_signing_key"
    });
    std::fs::write(
        &cfg.secrets_path,
        serde_json::to_string_pretty(&legacy_secrets).unwrap(),
    )
    .unwrap();

    let (app, state) = build_app(cfg, false).await.unwrap();
    // Existing sp_ prefix is preserved untouched
    assert_eq!(state.auth.proxy_credentials().0, "sp_legacy01");
    assert!(state.auth.is_setup_completed());

    let (st, _, body) = json_request(&app, Method::GET, "/api/v1/auth/setup-status", &[], None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["data"]["needs_setup"], json!(false));

    let (st_setup, _, err_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/setup",
        &[],
        Some(json!({ "username": "hacker", "password": "Password123!" })),
    )
    .await;
    assert_eq!(st_setup, StatusCode::FORBIDDEN);
    assert_eq!(err_body["error"]["code"], json!("SETUP_ALREADY_COMPLETED"));
}

#[tokio::test]
async fn test_cors_allowed_origins_and_cookie_secure_modes() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19603);
    cfg.allowed_origins = vec!["https://porvel.example.com".to_string()];
    cfg.cookie_secure = CookieSecureMode::Always;

    let (app, _) = build_app(cfg, false).await.unwrap();

    // Preflight CORS check for configured origin
    let preflight = Request::builder()
        .method(Method::OPTIONS)
        .uri("/api/v1/auth/setup-status")
        .header("Origin", "https://porvel.example.com")
        .header("Access-Control-Request-Method", "GET")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(preflight).await.unwrap();
    assert_eq!(
        resp.headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("https://porvel.example.com")
    );

    // Login without X-Forwarded-Proto still gets Secure cookie because CookieSecureMode::Always
    let (st, headers, _) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        &[],
        Some(json!({ "username": "admin", "password": "test-admin-pass-12345" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cookies: Vec<String> = headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert!(cookies.iter().any(|c| c.starts_with("porvel_session=") && c.contains("; Secure")));
}

#[tokio::test]
async fn test_static_list_preview_redaction_and_full_sync_pipeline() {
    let tmp = TempDir::new().unwrap();
    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19604);
    let (app, state) = build_app(cfg, true).await.unwrap();

    // Login via Bearer token
    let (st_login, _, login_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        &[],
        Some(json!({ "username": "admin", "password": "test-admin-pass-12345" })),
    )
    .await;
    assert_eq!(st_login, StatusCode::OK);
    let bearer = format!("Bearer {}", login_body["data"]["bearer_token"].as_str().unwrap());

    let raw_list = r#"
# Residential US & EU static proxies
// Commercial ISP list
http://user1:UltraSecretPW_A@198.51.100.10:8080#US Residential 01
https://user2:UltraSecretPW_B@198.51.100.11:8443|EU TLS Proxy
socks5://user3:UltraSecretPW_C@198.51.100.12:1080#JP Socks5
198.51.100.13:3128:user4:UltraSecretPW_D|SG Static
user5:UltraSecretPW_E@198.51.100.14:3129#DE ISP
198.51.100.15:9000
bad-line-without-port
"#;

    // 1. Test POST /api/v1/subscriptions/parse-static-preview
    let (st_prev, _, prev_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/subscriptions/parse-static-preview",
        &[("Authorization", &bearer)],
        Some(json!({
            "content": raw_list,
            "default_protocol": "socks5"
        })),
    )
    .await;
    assert_eq!(st_prev, StatusCode::OK);
    assert_eq!(prev_body["data"]["valid_count"], json!(6));
    assert_eq!(prev_body["data"]["invalid_lines"].as_array().unwrap().len(), 1);
    assert_eq!(prev_body["data"]["protocols"]["http"], json!(2));
    assert_eq!(prev_body["data"]["protocols"]["socks5"], json!(4));
    let prev_str = prev_body.to_string();
    for secret in [
        "UltraSecretPW_A",
        "UltraSecretPW_B",
        "UltraSecretPW_C",
        "UltraSecretPW_D",
        "UltraSecretPW_E",
    ] {
        assert!(!prev_str.contains(secret), "preview leaked secret {}", secret);
    }

    // 2. Create static_list upstream via API and verify DTO redaction
    let (st_create, _, create_body) = json_request(
        &app,
        Method::POST,
        "/api/v1/subscriptions",
        &[("Authorization", &bearer)],
        Some(json!({
            "name": "US Commercial Pool",
            "source_type": "static_list",
            "sub_store_ref": raw_list,
            "static_default_protocol": "socks5",
            "enabled": true
        })),
    )
    .await;
    assert_eq!(st_create, StatusCode::OK, "create failed: {}", create_body);
    let sub_id = create_body["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(create_body["data"]["source_type"], json!("static_list"));
    assert_eq!(create_body["data"]["static_default_protocol"], json!("socks5"));
    assert_eq!(create_body["data"]["static_line_count"], json!(7));
    assert_eq!(
        create_body["data"]["sub_store_ref_redacted"],
        json!("static_list (7 entries)")
    );
    let create_str = create_body.to_string();
    assert!(!create_str.contains("UltraSecretPW_A"));
    assert!(!create_str.contains("UltraSecretPW_D"));

    // 3. Test POST /api/v1/subscriptions/:id/test for static_list
    let (st_test, _, test_body) = json_request(
        &app,
        Method::POST,
        &format!("/api/v1/subscriptions/{}/test", sub_id),
        &[("Authorization", &bearer)],
        None,
    )
    .await;
    assert_eq!(st_test, StatusCode::OK);
    assert_eq!(test_body["data"]["ok"], json!(true));
    assert_eq!(test_body["data"]["proxy_count"], json!(6));
    assert!(!test_body.to_string().contains("UltraSecretPW_A"));

    // 4. Full sync pipeline (skips HTTP/SSRF, runs diff -> port allocation -> Mihomo publish)
    let run = state
        .sync_service
        .run_single_sync_blocking(&sub_id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run.status, "succeeded", "static sync failed: {:?}", run);
    assert_eq!(run.added_count, 6);
    assert_eq!(run.incompatible_count, 0);

    let runnable = state.db.get_runnable_nodes_with_ports().unwrap();
    assert_eq!(runnable.len(), 6);

    // 5. Verify OpenAPI JSON has Porvel title and zero sensitive Chinese/legacy brand terms
    let ext_app = build_external_router(state.clone());
    let mut oa_req = Request::builder()
        .method(Method::GET)
        .uri("/ext/v1/openapi.json")
        .body(Body::empty())
        .unwrap();
    oa_req
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            55555,
        ))));
    let oa_resp = ext_app.oneshot(oa_req).await.unwrap();
    assert_eq!(oa_resp.status(), StatusCode::OK);
    let oa_bytes = oa_resp.into_body().collect().await.unwrap().to_bytes();
    let oa_str = String::from_utf8_lossy(&oa_bytes);
    assert!(oa_str.contains("Porvel External Proxy Pool API"));
    assert!(!oa_str.contains("Sub-Proxy"));
    assert!(!oa_str.contains("机场"));
    assert!(!oa_str.contains("翻墙"));

    state.mihomo.stop_process();
}

#[tokio::test]
async fn test_start_embedded_server_dynamic_cors_and_graceful_shutdown() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19609);
    cfg.initial_admin_password = None; // Fresh setup mode
    // Use ephemeral ports (:0) to verify dynamic port binding & dynamic CORS origin wiring
    cfg.bind_addr = "127.0.0.1:0".to_string();
    cfg.ext_bind_addr = "127.0.0.1:0".to_string();

    let handle = start_embedded_server(cfg).await.unwrap();
    let admin_port = handle.admin_addr.port();
    let ext_port = handle.ext_addr.port();
    assert!(admin_port > 0);
    assert!(ext_port > 0);
    assert_ne!(admin_port, ext_port);

    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. /healthz responds ok
    let hz = client
        .get(format!("http://127.0.0.1:{}/healthz", admin_port))
        .send()
        .await
        .unwrap();
    assert_eq!(hz.status(), reqwest::StatusCode::OK);
    assert_eq!(hz.text().await.unwrap(), "ok");

    // 2. Dynamic desktop origin is allowed by CorsLayer
    let dynamic_origin = format!("http://127.0.0.1:{}", admin_port);
    let preflight = client
        .request(
            reqwest::Method::OPTIONS,
            format!("http://127.0.0.1:{}/api/v1/auth/setup-status", admin_port),
        )
        .header("Origin", &dynamic_origin)
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(
        preflight
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some(dynamic_origin.as_str())
    );

    // 3. External API responds on bound ext_addr
    let ext_hz = client
        .get(format!("http://127.0.0.1:{}/healthz", ext_port))
        .send()
        .await
        .unwrap();
    assert_eq!(ext_hz.status(), reqwest::StatusCode::OK);

    // 4. Graceful shutdown terminates HTTP servers & Mihomo cleanly
    handle.shutdown().await.unwrap();

    let after = client
        .get(format!("http://127.0.0.1:{}/healthz", admin_port))
        .send()
        .await;
    assert!(after.is_err(), "server should stop accepting connections after shutdown");
}
