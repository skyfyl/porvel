use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::routing::get;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use std::net::SocketAddr;
use sub_proxy_server::{build_app, build_external_router};
use sub_proxy_server::config::AppConfig;
use sub_proxy_server::mihomo::builder::build_mihomo_config;
use sub_proxy_server::models::CreateSubscriptionReq;
use sub_proxy_server::normalizer::parse_mihomo_yaml_proxies;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt;

async fn start_mock_sub_server(
    body_a: Arc<RwLock<(StatusCode, String)>>,
    body_b: Arc<RwLock<(StatusCode, String)>>,
) -> String {
    let a = body_a.clone();
    let b = body_b.clone();
    let app = Router::new()
        .route(
            "/sub-a",
            get(move || {
                let a = a.clone();
                async move {
                    let (st, text) = a.read().unwrap().clone();
                    (st, text)
                }
            }),
        )
        .route(
            "/sub-b",
            get(move || {
                let b = b.clone();
                async move {
                    let (st, text) = b.read().unwrap().clone();
                    (st, text)
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = bearer {
        builder = builder.header("Authorization", format!("Bearer {}", tok));
    }
    let req = if let Some(b) = body {
        builder = builder.header("Content-Type", "application/json");
        builder.body(Body::from(b.to_string())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let val: Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
    (status, val)
}

#[tokio::test]
async fn test_full_business_rules_and_mihomo_integration() {
    std::env::set_var("SUB_PROXY_ALLOW_LOCALHOST_FETCH", "1");

    let tmp = TempDir::new().unwrap();
    // Pick an unused high port range for this test's Mihomo controller & listeners
    let ctrl_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ctrl_port = ctrl_sock.local_addr().unwrap().port();
    drop(ctrl_sock);

    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), ctrl_port);
    let (app, state) = build_app(cfg.clone(), true).await.unwrap();

    // Pick a dedicated port pool for test listeners to avoid any conflict
    let pool_start: u16 = 28500;
    state.db.set_setting("port_pool_start", &pool_start.to_string()).unwrap();
    state.db.set_setting("port_pool_end", "28599").unwrap();
    state.db.set_setting("listen_ip", "127.0.0.1").unwrap();

    // 1. Verify unauthenticated API request is rejected with 401
    let (st, _) = send_json(&app, Method::GET, "/api/v1/subscriptions", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 2. Login and obtain Bearer token + verify Cookie CSRF protection
    let login_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header("Content-Type", "application/json")
        .body(Body::from(
            json!({"username":"admin","password":"test-admin-pass-12345"}).to_string(),
        ))
        .unwrap();
    let login_resp = app.clone().oneshot(login_req).await.unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let set_cookies: Vec<String> = login_resp
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert!(set_cookies.iter().any(|c| c.contains("porvel_session=") && c.contains("HttpOnly")));
    let login_bytes = login_resp.into_body().collect().await.unwrap().to_bytes();
    let login_json: Value = serde_json::from_slice(&login_bytes).unwrap();
    let token = login_json["data"]["bearer_token"].as_str().unwrap().to_string();

    // Cookie auth WITHOUT X-CSRF-Token on POST must fail with 403
    let session_kv = set_cookies
        .iter()
        .find(|c| c.starts_with("porvel_session="))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let csrf_fail_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/sync")
        .header("Cookie", session_kv)
        .header("Content-Type", "application/json")
        .body(Body::from(json!({"mode":"dry_run"}).to_string()))
        .unwrap();
    let csrf_resp = app.clone().oneshot(csrf_fail_req).await.unwrap();
    assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);

    // 3. Mock two airports with IDENTICAL node configs (BR-001 & BR-002!)
    let shared_yaml = r#"
proxies:
  - name: "香港 01"
    type: ss
    server: hk.example.net
    port: 443
    cipher: aes-128-gcm
    password: "super-secret-ss-password"
  - name: "日本 Reality"
    type: vless
    server: jp.example.net
    port: 443
    uuid: "11111111-2222-3333-4444-555555555555"
    tls: true
    servername: www.microsoft.com
    network: tcp
    flow: xtls-rprx-vision
    client-fingerprint: chrome
    reality-opts:
      public-key: "YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE"
      short-id: "01ab"
"#;
    let body_a = Arc::new(RwLock::new((StatusCode::OK, shared_yaml.to_string())));
    let body_b = Arc::new(RwLock::new((StatusCode::OK, shared_yaml.to_string())));
    let mock_base = start_mock_sub_server(body_a.clone(), body_b.clone()).await;

    let sub_a = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "上游源 A".into(),
            sub_store_ref: format!("{}/sub-a?token=SECRET_URL_TOK", mock_base),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();
    let sub_b = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "上游源 B".into(),
            sub_store_ref: format!("{}/sub-b?token=SECRET_URL_TOK_B", mock_base),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();

    // Sync Airport A (apply)
    let run_a = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_a.status, "succeeded");
    assert_eq!(run_a.added_count, 2);

    let nodes_a_before = state.db.get_nodes_by_subscription(&sub_a.id).unwrap();
    assert_eq!(nodes_a_before.len(), 2);
    let hk_node = nodes_a_before.iter().find(|n| n.display_name == "香港 01").unwrap();
    let jp_node = nodes_a_before.iter().find(|n| n.display_name == "日本 Reality").unwrap();
    let port_a0 = state.db.get_port_for_node(&hk_node.id).unwrap().unwrap().port;
    let port_a1 = state.db.get_port_for_node(&jp_node.id).unwrap().unwrap().port;
    assert_ne!(port_a0, port_a1);

    // Sync Airport B (identical nodes!) -> BR-002: must NOT merge, must get distinct ports, Airport A ports unchanged!
    let run_b = state
        .sync_service
        .run_single_sync_blocking(&sub_b.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_b.status, "succeeded");
    assert_eq!(run_b.added_count, 2);

    let nodes_b = state.db.get_nodes_by_subscription(&sub_b.id).unwrap();
    assert_eq!(nodes_b.len(), 2);
    let port_b0 = state.db.get_port_for_node(&nodes_b[0].id).unwrap().unwrap().port;
    let port_b1 = state.db.get_port_for_node(&nodes_b[1].id).unwrap().unwrap().port;
    // All 4 ports distinct
    let all_ports = [port_a0, port_a1, port_b0, port_b1];
    let uniq: std::collections::HashSet<u16> = all_ports.into_iter().collect();
    assert_eq!(uniq.len(), 4, "Identical nodes across 2 airports must get 4 distinct ports");

    // Verify Mihomo is actually listening on all 4 ports!
    for &p in &all_ports {
        assert!(
            tokio::net::TcpStream::connect(("127.0.0.1", p)).await.is_ok(),
            "Mihomo listener port {} must be open",
            p
        );
    }

    // 4. Verify API redaction: GET /subscriptions, GET /nodes, GET /ports must NEVER expose secrets!
    let (st_subs, subs_json) = send_json(&app, Method::GET, "/api/v1/subscriptions", Some(&token), None).await;
    assert_eq!(st_subs, StatusCode::OK);
    let subs_str = subs_json.to_string();
    assert!(!subs_str.contains("SECRET_URL_TOK"));

    let (st_nodes, nodes_json) = send_json(&app, Method::GET, "/api/v1/nodes", Some(&token), None).await;
    assert_eq!(st_nodes, StatusCode::OK);
    let nodes_str = nodes_json.to_string();
    assert!(!nodes_str.contains("super-secret-ss-password"));
    assert!(!nodes_str.contains("11111111-2222-3333-4444-555555555555"));

    let (_, proxy_pass) = state.auth.proxy_credentials();
    let (st_ports, ports_json) = send_json(&app, Method::GET, "/api/v1/ports", Some(&token), None).await;
    assert_eq!(st_ports, StatusCode::OK);
    assert!(!ports_json.to_string().contains(&proxy_pass));

    // 5. Verify order shuffle + rename + confident password update all preserve exact same ports!
    let modified_a = r#"
proxies:
  - name: "日本 Reality"
    type: vless
    server: jp.example.net
    port: 443
    uuid: "99999999-2222-3333-4444-555555555555"
    tls: true
    servername: www.microsoft.com
    network: tcp
    flow: xtls-rprx-vision
    client-fingerprint: chrome
    reality-opts:
      public-key: "YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE"
      short-id: "01ab"
  - name: "香港 01 - 改名版"
    type: ss
    server: hk.example.net
    port: 443
    cipher: aes-128-gcm
    password: "super-secret-ss-password"
"#;
    *body_a.write().unwrap() = (StatusCode::OK, modified_a.to_string());
    let run_a2 = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_a2.status, "succeeded");
    assert_eq!(run_a2.renamed_count, 1);
    assert_eq!(run_a2.modified_count, 1);
    assert_eq!(run_a2.added_count, 0);
    assert_eq!(state.db.get_port_for_node(&hk_node.id).unwrap().unwrap().port, port_a0);
    assert_eq!(state.db.get_port_for_node(&jp_node.id).unwrap().unwrap().port, port_a1);

    // 6. Temporary absence -> MISSING (port reserved) -> Recovery -> exact same port!
    let only_one_a = r#"
proxies:
  - name: "香港 01 - 改名版"
    type: ss
    server: hk.example.net
    port: 443
    cipher: aes-128-gcm
    password: "super-secret-ss-password"
"#;
    *body_a.write().unwrap() = (StatusCode::OK, only_one_a.to_string());
    let run_a3 = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_a3.status, "succeeded");
    assert_eq!(run_a3.missing_count, 1);
    assert_eq!(state.db.get_node(&jp_node.id).unwrap().unwrap().status, "MISSING");
    assert_eq!(state.db.get_port_for_node(&jp_node.id).unwrap().unwrap().status, "reserved");

    // Reappear within grace period -> recovered with exact same port!
    *body_a.write().unwrap() = (StatusCode::OK, modified_a.to_string());
    let run_a4 = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_a4.status, "succeeded");
    assert_eq!(run_a4.recovered_count, 1);
    assert_eq!(state.db.get_node(&jp_node.id).unwrap().unwrap().status, "ACTIVE");
    assert_eq!(state.db.get_port_for_node(&jp_node.id).unwrap().unwrap().port, port_a1);

    // 7. Empty result protection (BR-006) & HTML login page rejection & failure isolation (BR-005)!
    *body_a.write().unwrap() = (StatusCode::OK, "proxies: []\n".to_string());
    let run_empty = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_empty.status, "failed");
    assert_eq!(run_empty.error_code.as_deref(), Some("EMPTY_RESULT_PROTECTED"));
    // Airport A nodes are STILL intact!
    assert_eq!(
        state
            .db
            .get_nodes_by_subscription(&sub_a.id)
            .unwrap()
            .iter()
            .filter(|n| n.status == "ACTIVE")
            .count(),
        2
    );

    *body_a.write().unwrap() = (StatusCode::OK, "<!DOCTYPE html><html><body>Login</body></html>".to_string());
    let run_html = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_html.status, "failed");
    assert_eq!(run_html.error_code.as_deref(), Some("SUBSCRIPTION_RETURNED_HTML"));

    // 8. Verify rollback rejects failed revisions AND succeeds on applied revisions
    let revs = state.db.list_config_revisions(10).unwrap();
    let applied_rev = revs.iter().find(|r| r.status == "applied").unwrap();
    let rolled = state.mihomo.rollback_to_revision(&state.db, &applied_rev.id).await.unwrap();
    assert_eq!(rolled.status, "rolled_back");

    // 8b. Verify two-phase atomicity: when Mihomo publish fails (e.g. degraded), DB & secrets MUST NOT diverge!
    let nodes_count_before = state.db.get_nodes_by_subscription(&sub_a.id).unwrap().len();
    let ports_count_before = state.db.list_all_port_allocations().unwrap().len();
    let (old_pu, old_pp) = state.auth.proxy_credentials();

    // Put system in degraded state to force publish failure
    state.db.set_setting("system_state", "degraded").unwrap();
    let three_nodes_a = format!(
        "{}\n  - {{ name: \"ShouldNotCommit\", type: ss, server: nocommit.test, port: 443, cipher: aes-128-gcm, password: \"pw3\" }}\n",
        modified_a
    );
    *body_a.write().unwrap() = (StatusCode::OK, three_nodes_a.clone());

    let run_degraded = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_degraded.status, "failed");
    assert_eq!(run_degraded.error_code.as_deref(), Some("MIHOMO_PUBLISH_FAILED"));
    // DB MUST remain completely unchanged!
    assert_eq!(
        state.db.get_nodes_by_subscription(&sub_a.id).unwrap().len(),
        nodes_count_before,
        "Failed Mihomo publish must NOT commit new nodes to SQLite"
    );
    assert_eq!(
        state.db.list_all_port_allocations().unwrap().len(),
        ports_count_before,
        "Failed Mihomo publish must NOT allocate ports in SQLite"
    );

    // Sync-all while degraded must also leave DB untouched and mark global run failed
    let run_all_degraded = state
        .sync_service
        .run_all_sync_blocking("manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_all_degraded.status, "failed");
    assert_eq!(
        state.db.get_nodes_by_subscription(&sub_a.id).unwrap().len(),
        nodes_count_before
    );

    // Port reassign, node toggle, subscription disable, and proxy cred rotation while degraded must NOT mutate DB/secrets!
    let (st_reassign_fail, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/reassign", port_a0),
        Some(&token),
        Some(json!({"new_port": 28550, "confirm": true})),
    )
    .await;
    assert_eq!(st_reassign_fail, StatusCode::CONFLICT);
    assert_eq!(
        state.db.get_port_for_node(&hk_node.id).unwrap().unwrap().port,
        port_a0,
        "Failed port reassign must NOT mutate DB"
    );

    let (st_rotate_fail, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/rotate-proxy-credentials",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_rotate_fail, StatusCode::CONFLICT);
    assert_eq!(
        state.auth.proxy_credentials(),
        (old_pu, old_pp),
        "Failed credential rotation must NOT overwrite secrets.json"
    );

    let (st_sub_disable_fail, _) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/subscriptions/{}", sub_a.id),
        Some(&token),
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(st_sub_disable_fail, StatusCode::CONFLICT);
    assert!(
        state.db.get_subscription(&sub_a.id).unwrap().unwrap().enabled,
        "Failed subscription disable must NOT mutate DB"
    );

    // Restore healthy state and verify happy-path port reassignment + atomic settings validation
    state.db.set_setting("system_state", "healthy").unwrap();

    // Settings validation must be atomic (no partial write if later field is invalid)
    let (st_bad_settings, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"port_pool_start": 21000, "delete_grace_hours": 9999})),
    )
    .await;
    assert_eq!(st_bad_settings, StatusCode::BAD_REQUEST);
    assert_eq!(
        state.db.get_settings().unwrap().port_pool_start,
        pool_start,
        "Invalid settings request must not partially write earlier fields"
    );

    // Happy-path port reassignment -> DB updated AND Mihomo listens on new port!
    let new_port: u16 = 28560;
    let (st_reassign_ok, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/reassign", port_a0),
        Some(&token),
        Some(json!({"new_port": new_port, "confirm": true})),
    )
    .await;
    assert_eq!(st_reassign_ok, StatusCode::OK);
    assert_eq!(
        state.db.get_port_for_node(&hk_node.id).unwrap().unwrap().port,
        new_port
    );
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", new_port))
            .await
            .is_ok(),
        "Reassigned port must be open in Mihomo"
    );

    // 8c. Verify INCOMPATIBLE node does not get a port on re-sync, and rollback rejects failed revisions
    let with_incomp = format!(
        "{}\n  - {{ name: \"BadProtoNode\", type: unsupportedproto, server: bad.test, port: 443 }}\n",
        modified_a
    );
    *body_a.write().unwrap() = (StatusCode::OK, with_incomp);
    let run_inc1 = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_inc1.status, "succeeded");
    let bad_node = state
        .db
        .get_nodes_by_subscription(&sub_a.id)
        .unwrap()
        .into_iter()
        .find(|n| n.display_name == "BadProtoNode")
        .unwrap();
    assert_eq!(bad_node.status, "INCOMPATIBLE");
    assert!(state.db.get_port_for_node(&bad_node.id).unwrap().is_none());

    // Re-sync unchanged -> INCOMPATIBLE node MUST STILL have NO port allocated!
    let run_inc2 = state
        .sync_service
        .run_single_sync_blocking(&sub_a.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_inc2.status, "succeeded");
    assert!(
        state.db.get_port_for_node(&bad_node.id).unwrap().is_none(),
        "INCOMPATIBLE node must never receive a port on subsequent unchanged sync"
    );

    // Verify rollback rejects failed config revisions
    let failed_rev = state
        .db
        .create_config_revision("deadbeef", "/tmp/nonexistent.yaml", 0, 0, "failed")
        .unwrap();
    let rb_fail = state
        .mihomo
        .rollback_to_revision(&state.db, &failed_rev.id)
        .await;
    assert!(rb_fail.is_err(), "Must reject rolling back to failed revision");

    // 8d. Verify switching listen_ip to non-127.0.0.1 (0.0.0.0 and back, or real LAN IP) succeeds!
    let (st_listen_ok, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"listen_ip": "0.0.0.0"})),
    )
    .await;
    assert_eq!(st_listen_ok, StatusCode::OK);
    assert_eq!(state.db.get_settings().unwrap().listen_ip, "0.0.0.0");

    // Switching listen_ip to an unbindable IP must fail & rollback Mihomo AND leave DB listen_ip untouched!
    let (st_listen_bad, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"listen_ip": "203.0.113.1"})),
    )
    .await;
    assert!(!st_listen_bad.is_success());
    assert_eq!(
        state.db.get_settings().unwrap().listen_ip,
        "0.0.0.0",
        "Failed listen_ip change must NOT persist broken IP to DB"
    );
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", new_port))
            .await
            .is_ok(),
        "Existing listener must remain working after failed listen_ip rollback"
    );

    // 8e. Verify real LAN IP listen_ip works end-to-end (previously failed because reload_or_start hardcoded 127.0.0.1!)
    if let Some(real_lan) = sub_proxy_server::config::detect_lan_ip() {
        if real_lan != "127.0.0.1" {
            let (st_lan, _) = send_json(
                &app,
                Method::PATCH,
                "/api/v1/system/settings",
                Some(&token),
                Some(json!({"listen_ip": real_lan})),
            )
            .await;
            assert_eq!(st_lan, StatusCode::OK, "Switching listen_ip to real LAN IP {} must succeed", real_lan);
            assert!(
                tokio::net::TcpStream::connect((real_lan.as_str(), new_port))
                    .await
                    .is_ok(),
                "Mihomo listener must be open on LAN IP {}:{}",
                real_lan,
                new_port
            );
            // Switch back to 127.0.0.1 for remaining assertions
            let (st_back, _) = send_json(
                &app,
                Method::PATCH,
                "/api/v1/system/settings",
                Some(&token),
                Some(json!({"listen_ip": "127.0.0.1"})),
            )
            .await;
            assert_eq!(st_back, StatusCode::OK);
        }
    }

    // 8e2. Verify toggling proxy_auth_enabled dynamically reloads Mihomo config (with/without `users`)
    let (st_creds_off, creds_off_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/credentials", new_port),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_creds_off, StatusCode::OK);
    assert_eq!(creds_off_json["data"]["auth_enabled"], json!(false));
    assert!(!creds_off_json["data"]["local_http_url"].as_str().unwrap().contains('@'));
    let yaml_off = std::fs::read_to_string(cfg.current_config_path()).unwrap();
    assert!(!yaml_off.contains("users:"), "current.yaml must omit listener users when proxy_auth_enabled=false");

    let (st_auth_on, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"proxy_auth_enabled": true})),
    )
    .await;
    assert_eq!(st_auth_on, StatusCode::OK);
    assert!(state.db.get_settings().unwrap().proxy_auth_enabled);
    let yaml_on = std::fs::read_to_string(cfg.current_config_path()).unwrap();
    assert!(yaml_on.contains("users:"), "current.yaml must include listener users when proxy_auth_enabled=true");
    let (st_creds_on, creds_on_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/credentials", new_port),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_creds_on, StatusCode::OK);
    assert_eq!(creds_on_json["data"]["auth_enabled"], json!(true));
    assert!(creds_on_json["data"]["local_http_url"].as_str().unwrap().contains('@'));

    // Toggle back to false
    let (st_auth_off2, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"proxy_auth_enabled": false})),
    )
    .await;
    assert_eq!(st_auth_off2, StatusCode::OK);
    assert!(!state.db.get_settings().unwrap().proxy_auth_enabled);

    // 8f. Verify IDENTITY_AMBIGUOUS persists across re-sync and can be resolved via PATCH /nodes/:id
    let amb_sub = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "歧义测试上游源".into(),
            sub_store_ref: format!("{}/sub-b", mock_base),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();
    let amb_yaml_1 = r#"
proxies:
  - { name: "Amb1", type: ss, server: amb.example.test, port: 443, cipher: aes-128-gcm, password: "old1" }
  - { name: "Amb2", type: ss, server: amb.example.test, port: 443, cipher: aes-128-gcm, password: "old2" }
"#;
    let amb_yaml_2 = r#"
proxies:
  - { name: "Amb3", type: ss, server: amb.example.test, port: 443, cipher: aes-128-gcm, password: "new1" }
  - { name: "Amb4", type: ss, server: amb.example.test, port: 443, cipher: aes-128-gcm, password: "new2" }
"#;
    *body_b.write().unwrap() = (StatusCode::OK, amb_yaml_1.to_string());
    let _ = state
        .sync_service
        .run_single_sync_blocking(&amb_sub.id, "manual", "apply", false)
        .await
        .unwrap();
    *body_b.write().unwrap() = (StatusCode::OK, amb_yaml_2.to_string());
    let run_amb1 = state
        .sync_service
        .run_single_sync_blocking(&amb_sub.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_amb1.status, "succeeded");
    assert_eq!(run_amb1.ambiguous_count, 2);

    // Re-sync same YAML -> ambiguous nodes MUST remain IDENTITY_AMBIGUOUS (NOT auto-activated!)
    let run_amb2 = state
        .sync_service
        .run_single_sync_blocking(&amb_sub.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run_amb2.status, "succeeded");
    let amb_nodes: Vec<_> = state
        .db
        .get_nodes_by_subscription(&amb_sub.id)
        .unwrap()
        .into_iter()
        .filter(|n| n.status == "IDENTITY_AMBIGUOUS")
        .collect();
    assert_eq!(amb_nodes.len(), 2, "IDENTITY_AMBIGUOUS nodes must not silently auto-activate on re-sync");
    assert!(state.db.get_port_for_node(&amb_nodes[0].id).unwrap().is_none());

    // Admin resolves first ambiguous node to ACTIVE -> gets a port and opens live listener!
    let (st_resolve, resolve_json) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/nodes/{}", amb_nodes[0].id),
        Some(&token),
        Some(json!({"resolve_status": "ACTIVE", "apply_now": true})),
    )
    .await;
    assert_eq!(st_resolve, StatusCode::OK);
    assert_eq!(resolve_json["data"]["status"], "ACTIVE");
    let resolved_port = resolve_json["data"]["local_port"].as_u64().unwrap() as u16;
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", resolved_port))
            .await
            .is_ok(),
        "Resolved ambiguous node listener port {} must be open in Mihomo",
        resolved_port
    );

    // 9. Multi-protocol Mihomo -t validation (SS, SSR, VMess, VLESS Reality, Trojan, Hysteria2, TUIC, AnyTLS)
    let multi_proto_yaml = r#"
proxies:
  - { name: "p_ss", type: ss, server: 1.1.1.1, port: 443, cipher: aes-128-gcm, password: "p1" }
  - { name: "p_ssr", type: ssr, server: 1.1.1.2, port: 443, cipher: aes-256-cfb, password: "p2", obfs: plain, protocol: origin }
  - { name: "p_vmess", type: vmess, server: 1.1.1.3, port: 443, uuid: "11111111-1111-1111-1111-111111111111", alterId: 0, cipher: auto }
  - { name: "p_vless", type: vless, server: 1.1.1.4, port: 443, uuid: "22222222-2222-2222-2222-222222222222", tls: true, servername: example.com, reality-opts: { public-key: "YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE", short-id: "01" } }
  - { name: "p_trojan", type: trojan, server: 1.1.1.5, port: 443, password: "tpw", sni: example.com }
  - { name: "p_hy2", type: hysteria2, server: 1.1.1.6, port: 443, password: "hpw", sni: example.com }
  - { name: "p_tuic", type: tuic, server: 1.1.1.7, port: 443, uuid: "33333333-3333-3333-3333-333333333333", password: "tpw", sni: example.com }
  - { name: "p_anytls", type: anytls, server: 1.1.1.8, port: 443, password: "apw", sni: example.com }
"#;
    let parsed_multi = parse_mihomo_yaml_proxies(multi_proto_yaml).unwrap();
    assert_eq!(parsed_multi.len(), 8);
    assert!(parsed_multi.iter().all(|n| n.compatible));

    let now = chrono::Utc::now().to_rfc3339();
    let multi_rows: Vec<_> = parsed_multi
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            (
                sub_proxy_server::models::NodeRow {
                    id: format!("m_{}", i),
                    subscription_id: sub_a.id.clone(),
                    source_node_id: None,
                    logical_key: format!("lk_m_{}", i),
                    config_fingerprint: n.config_fingerprint,
                    display_name: n.display_name.clone(),
                    mihomo_name: format!("M01__{}__{}", n.display_name, i),
                    protocol: n.protocol,
                    server: n.server,
                    server_port: n.server_port,
                    normalized_config: n.normalized_config_json,
                    incompatible_reason: None,
                    status: "ACTIVE".into(),
                    enabled: true,
                    first_seen_at: now.clone(),
                    last_seen_at: now.clone(),
                    missing_since: None,
                    deleted_at: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
                28600 + i as u16,
            )
        })
        .collect();
    let settings = state.db.get_settings().unwrap();
    let built_multi = build_mihomo_config(&multi_rows, &settings, ctrl_port, "s", "u", "p").unwrap();
    let multi_path = tmp.path().join("multi_proto_test.yaml");
    std::fs::write(&multi_path, &built_multi.yaml_content).unwrap();
    state
        .mihomo
        .validate_config_file(&multi_path)
        .expect("All 8 protocols (SS/SSR/VMess/VLESS Reality/Trojan/Hysteria2/TUIC/AnyTLS) must pass mihomo -t");

    // 10. External Proxy API integration tests (isolated port, IP whitelist, pick, cooldown, OpenAPI)
    let ext_router = build_external_router(state.clone());
    let ext_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ext_addr = ext_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(
            ext_listener,
            ext_router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let ext_base = format!("http://{}", ext_addr);
    let http_client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 10a. Admin paths MUST NOT exist on external port (404)
    let admin_probe = http_client
        .get(format!("{}/api/v1/subscriptions", ext_base))
        .send()
        .await
        .unwrap();
    assert_eq!(admin_probe.status(), reqwest::StatusCode::NOT_FOUND);

    // 10b. OpenAPI JSON & offline Swagger UI docs work cleanly
    let oapi_resp = http_client
        .get(format!("{}/ext/v1/openapi.json", ext_base))
        .send()
        .await
        .unwrap();
    assert_eq!(oapi_resp.status(), reqwest::StatusCode::OK);
    let oapi_json: Value = oapi_resp.json().await.unwrap();
    assert!(oapi_json["paths"]["/ext/v1/proxies/pick"].is_object());
    let docs_resp = http_client
        .get(format!("{}/ext/v1/docs/", ext_base))
        .send()
        .await
        .unwrap();
    assert_eq!(docs_resp.status(), reqwest::StatusCode::OK);

    // 10c. List proxies, airports, stats & pick strategies
    let list_resp: Value = http_client
        .get(format!("{}/ext/v1/proxies?region=HK", ext_base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(list_resp["data"]["total"].as_u64().unwrap() >= 1);

    let pick_resp: Value = http_client
        .get(format!("{}/ext/v1/proxies/pick?region=HK&strategy=lowest_latency", ext_base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let picked_port = pick_resp["data"]["proxy"]["port"].as_u64().unwrap() as u16;
    assert_eq!(pick_resp["data"]["proxy"]["host"], "127.0.0.1");

    // Sticky pick via POST returns consistent port
    let sticky1: Value = http_client
        .post(format!("{}/ext/v1/proxies/pick", ext_base))
        .json(&json!({"strategy": "sticky", "session_key": "crawler_1", "count": 1}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sticky2: Value = http_client
        .post(format!("{}/ext/v1/proxies/pick", ext_base))
        .json(&json!({"strategy": "sticky", "session_key": "crawler_1", "count": 1}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sticky1["data"]["proxy"]["port"], sticky2["data"]["proxy"]["port"]);

    // 10d. Report failure -> enters cooldown -> visible in admin API -> clear via report-success
    let fail_resp: Value = http_client
        .post(format!("{}/ext/v1/proxies/{}/report-failure", ext_base, picked_port))
        .json(&json!({"reason": "timeout"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fail_resp["data"]["pool_status"], "cooldown");

    let (st_cd, cd_json) = send_json(
        &app,
        Method::GET,
        "/api/v1/system/external-api/cooldowns",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_cd, StatusCode::OK);
    assert!(cd_json["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["port"].as_u64() == Some(picked_port as u64)));

    let succ_resp: Value = http_client
        .post(format!("{}/ext/v1/proxies/{}/report-success", ext_base, picked_port))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(succ_resp["data"]["cleared_cooldown"], true);

    // 10e. Proxy credentials MUST NOT leak via external API when proxy_auth_enabled=true & expose=false
    let (st_en_auth, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"proxy_auth_enabled": true, "external_api_expose_proxy_credentials": false})),
    )
    .await;
    assert_eq!(st_en_auth, StatusCode::OK);
    let port_detail: Value = http_client
        .get(format!("{}/ext/v1/proxies/{}", ext_base, picked_port))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(port_detail["data"]["auth_required"], true);
    assert!(!port_detail["data"]["http_proxy"].as_str().unwrap().contains('@'));

    // 10f. IP whitelist enforcement ignores forged X-Forwarded-For & wildcard 0.0.0.0/0 is rejected
    let (st_wild, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"external_api_ip_whitelist": "0.0.0.0/0"})),
    )
    .await;
    assert_eq!(st_wild, StatusCode::BAD_REQUEST);

    let (st_wl, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"external_api_ip_whitelist": "10.0.0.0/8"})),
    )
    .await;
    assert_eq!(st_wl, StatusCode::OK);
    let blocked_resp = http_client
        .get(format!("{}/ext/v1/proxies", ext_base))
        .header("X-Forwarded-For", "10.0.0.5")
        .send()
        .await
        .unwrap();
    assert_eq!(blocked_resp.status(), reqwest::StatusCode::FORBIDDEN);
    let blocked_json: Value = blocked_resp.json().await.unwrap();
    assert_eq!(blocked_json["error"]["code"], "IP_NOT_ALLOWED");

    // Restore whitelist and test disabling external_api_enabled
    let (st_dis, _) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({
            "external_api_ip_whitelist": "127.0.0.1/32,192.168.0.0/16",
            "external_api_enabled": false
        })),
    )
    .await;
    assert_eq!(st_dis, StatusCode::OK);
    let dis_resp = http_client
        .get(format!("{}/ext/v1/proxies", ext_base))
        .send()
        .await
        .unwrap();
    assert_eq!(dis_resp.status(), reqwest::StatusCode::FORBIDDEN);
    let dis_json: Value = dis_resp.json().await.unwrap();
    assert_eq!(dis_json["error"]["code"], "EXTERNAL_API_DISABLED");

    // Cleanly stop managed mihomo
    state.mihomo.stop_process();
}

#[tokio::test]
async fn test_proxy_groups_end_to_end_with_mihomo() {
    std::env::set_var("SUB_PROXY_ALLOW_LOCALHOST_FETCH", "1");

    let tmp = TempDir::new().unwrap();
    let ctrl_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ctrl_port = ctrl_sock.local_addr().unwrap().port();
    drop(ctrl_sock);

    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), ctrl_port);
    let (app, state) = build_app(cfg.clone(), true).await.unwrap();

    // Dedicated non-overlapping test port ranges for nodes & groups
    state.db.set_setting("port_pool_start", "28700").unwrap();
    state.db.set_setting("port_pool_end", "28799").unwrap();
    state.db.set_setting("group_port_pool_start", "31700").unwrap();
    state.db.set_setting("group_port_pool_end", "31799").unwrap();
    state.db.set_setting("listen_ip", "127.0.0.1").unwrap();

    // Login
    let (st_login, login_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({"username":"admin","password":"test-admin-pass-12345"})),
    )
    .await;
    assert_eq!(st_login, StatusCode::OK);
    let token = login_json["data"]["bearer_token"].as_str().unwrap().to_string();

    // Start mock subscription with HK nodes, US node, and a notice node
    let sub_yaml = r#"
proxies:
  - { name: "HK IPLC 01", type: ss, server: 1.1.1.1, port: 443, cipher: aes-128-gcm, password: "p1" }
  - { name: "香港 BGP 02", type: vless, server: 1.1.1.2, port: 443, uuid: "11111111-1111-1111-1111-111111111111" }
  - { name: "US FakeHK 03", type: ss, server: 1.1.1.3, port: 443, cipher: aes-128-gcm, password: "p3" }
  - { name: "剩余流量: 香港套餐 99GB", type: ss, server: 1.1.1.4, port: 443, cipher: aes-128-gcm, password: "p4" }
"#;
    let body_a = Arc::new(RwLock::new((StatusCode::OK, sub_yaml.to_string())));
    let body_b = Arc::new(RwLock::new((StatusCode::OK, "proxies: []".to_string())));
    let mock_base = start_mock_sub_server(body_a.clone(), body_b).await;

    let sub = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "GroupTestUpstream".into(),
            sub_store_ref: format!("{}/sub-a", mock_base),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();

    // Sync nodes synchronously
    let run = state
        .sync_service
        .run_single_sync_blocking(&sub.id, "manual", "apply", true)
        .await
        .unwrap();
    assert_eq!(run.status, "succeeded", "sync run failed: {:?}", run);

    // Set GeoIP egress country code = HK on "US FakeHK 03" to prove GeoIP-first matching
    let runnable_nodes = state.db.get_runnable_nodes_with_ports().unwrap();
    assert_eq!(runnable_nodes.len(), 4);
    let fake_us = runnable_nodes
        .iter()
        .find(|(n, _)| n.display_name == "US FakeHK 03")
        .unwrap();
    state
        .db
        .update_node_egress(
            &fake_us.0.id,
            "103.1.2.3",
            Some("HK"),
            Some("香港"),
            &chrono::Utc::now().to_rfc3339(),
        )
        .unwrap();

    // 1. Preview HK group (GeoIP-first + exclude_notice=true): should match 3 nodes (HK IPLC 01, 香港 BGP 02, US FakeHK 03 via GeoIP), excluding notice node
    let (st_prev, prev_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups/preview",
        Some(&token),
        Some(json!({
            "group_type": "url-test",
            "filter": { "regions": ["香港"], "exclude_notice": true }
        })),
    )
    .await;
    assert_eq!(st_prev, StatusCode::OK);
    assert_eq!(prev_json["data"]["member_count"], 3);
    assert_eq!(prev_json["data"]["is_empty"], false);

    // 2. Create HK url-test group with default Cloudflare generate_204 URL
    let (st_create, create_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "香港优选",
            "group_type": "url-test",
            "enabled": true,
            "filter": { "regions": ["HK"], "exclude_notice": true },
            "test_url": "http://cp.cloudflare.com/generate_204",
            "expected_status": "204",
            "interval_secs": 300,
            "timeout_ms": 5000,
            "tolerance_ms": 50,
            "lazy": false,
            "max_failed_times": 3
        })),
    )
    .await;
    assert_eq!(st_create, StatusCode::OK, "create group failed: {:?}", create_json);
    let hk_grp_id = create_json["data"]["group"]["id"].as_str().unwrap().to_string();
    let hk_port = create_json["data"]["group"]["port"].as_u64().unwrap() as u16;
    assert!(
        (31700..=31799).contains(&hk_port),
        "group port {} must be allocated in dedicated 31700-31799 pool",
        hk_port
    );
    assert_eq!(create_json["data"]["group"]["member_count"], 3);

    // Verify Mihomo actually opened TCP listener on hk_port!
    let tcp_ok = tokio::net::TcpStream::connect(("127.0.0.1", hk_port))
        .await
        .is_ok();
    assert!(tcp_ok, "Mihomo must be actively listening on group port {}", hk_port);

    // 3. Create empty fallback group (region JP -> 0 nodes -> REJECT placeholder)
    let (st_empty, empty_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "日本主备",
            "group_type": "fallback",
            "filter": { "regions": ["JP"], "exclude_notice": true }
        })),
    )
    .await;
    assert_eq!(st_empty, StatusCode::OK, "empty group create failed: {:?}", empty_json);
    assert_eq!(empty_json["data"]["group"]["is_empty"], true);
    let empty_grp_id = empty_json["data"]["group"]["id"].as_str().unwrap().to_string();
    let empty_port = empty_json["data"]["group"]["port"].as_u64().unwrap() as u16;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", empty_port)).await.is_ok());

    // 4. Create load-balance group with regex filter & sticky-sessions
    let (st_lb, lb_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "香港均衡",
            "group_type": "load-balance",
            "lb_strategy": "sticky-sessions",
            "filter": { "name_regex": "IPLC|BGP", "exclude_notice": true }
        })),
    )
    .await;
    assert_eq!(st_lb, StatusCode::OK, "lb group create failed: {:?}", lb_json);
    assert_eq!(lb_json["data"]["group"]["member_count"], 2);

    // Verify generated current.yaml contains proxy-groups with REJECT placeholder and sticky-sessions
    let current_yaml = std::fs::read_to_string(cfg.current_config_path()).unwrap();
    assert!(current_yaml.contains("proxy-groups:"));
    assert!(current_yaml.contains("REJECT"));
    assert!(current_yaml.contains("sticky-sessions"));

    // 5. Runtime status against live Mihomo Controller
    let (st_rt, rt_json) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/groups/{}/runtime", hk_grp_id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_rt, StatusCode::OK);
    assert_eq!(rt_json["data"]["mihomo_available"], true);
    assert_eq!(rt_json["data"]["members"].as_array().unwrap().len(), 3);

    // 6. External API `/ext/v1/groups` & OpenAPI spec
    let ext_router = build_external_router(state.clone());
    let ext_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ext_addr = ext_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(
            ext_listener,
            ext_router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let ext_base = format!("http://{}", ext_addr);
    let http_client = reqwest::Client::builder().no_proxy().build().unwrap();

    let ext_groups: Value = http_client
        .get(format!("{}/ext/v1/groups", ext_base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ext_groups["data"]["total"], 3);
    let oapi_json: Value = http_client
        .get(format!("{}/ext/v1/openapi.json", ext_base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(oapi_json["paths"]["/ext/v1/groups"].is_object());

    // 7. Ports API displays group port with port_kind="group"
    let (st_ports, ports_json) = send_json(
        &app,
        Method::GET,
        "/api/v1/ports?page=1&page_size=100",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_ports, StatusCode::OK);
    let has_group_port = ports_json["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["port"] == hk_port && p["port_kind"] == "group" && p["group_name"] == "香港优选");
    assert!(has_group_port, "Ports API must expose group ports with port_kind='group'");

    // 8. Validation errors (userinfo URL, duplicate name, port conflict) never isolate nodes
    let (st_bad_url, bad_url_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "非法URL",
            "group_type": "url-test",
            "filter": { "regions": ["HK"] },
            "test_url": "http://user:pass@cp.cloudflare.com/generate_204"
        })),
    )
    .await;
    assert_eq!(st_bad_url, StatusCode::BAD_REQUEST);
    assert_eq!(bad_url_json["error"]["code"], "GROUP_INVALID_PARAM");

    let (st_dup, dup_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "香港优选",
            "group_type": "url-test",
            "filter": { "regions": ["HK"] }
        })),
    )
    .await;
    assert_eq!(st_dup, StatusCode::CONFLICT);
    assert_eq!(dup_json["error"]["code"], "GROUP_NAME_EXISTS");

    // 9. Decision #7: corrupted group in DB is skipped during auto-sync publish without marking any node INCOMPATIBLE
    state
        .db
        .with_conn(|conn| {
            conn.execute(
                "UPDATE proxy_groups SET group_type = 'invalid-mihomo-type' WHERE id = ?1",
                rusqlite::params![&empty_grp_id],
            )?;
            Ok(())
        })
        .unwrap();
    let outcome = state
        .mihomo
        .publish_from_db(&state.db, &state.auth, true)
        .await
        .expect("non-strict publish must skip broken group and succeed");
    assert!(
        outcome.skipped_group_names.contains(&"日本主备".to_string()),
        "broken group must be recorded in skipped_group_names"
    );
    assert!(
        outcome.isolated_incompatible_node_ids.is_empty(),
        "nodes must NOT be isolated when only a group config is invalid"
    );
    // Restore group_type so delete works cleanly
    state
        .db
        .with_conn(|conn| {
            conn.execute(
                "UPDATE proxy_groups SET group_type = 'fallback' WHERE id = ?1",
                rusqlite::params![&empty_grp_id],
            )?;
            Ok(())
        })
        .unwrap();

    // 9b. Subscription sync adds a new HK node -> group members auto-refresh while keeping hk_port unchanged!
    let updated_sub_yaml = format!(
        "{}\n  - {{ name: \"HK NewNode 05\", type: ss, server: 1.1.1.5, port: 443, cipher: aes-128-gcm, password: \"p5\" }}\n",
        sub_yaml
    );
    *body_a.write().unwrap() = (StatusCode::OK, updated_sub_yaml);
    let run2 = state
        .sync_service
        .run_single_sync_blocking(&sub.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run2.status, "succeeded");
    let (st_det2, det2_json) = send_json(
        &app,
        Method::GET,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_det2, StatusCode::OK);
    assert_eq!(det2_json["data"]["member_count"], 4, "HK group must auto-include newly synced HK node");
    assert_eq!(det2_json["data"]["port"], hk_port, "group port must remain stable across subscription sync");

    // 9c. Test group port endpoints: POST /ports/:port/credentials & POST /ports/:port/test
    let (st_gcreds, gcreds_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/credentials", hk_port),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_gcreds, StatusCode::OK);
    assert_eq!(gcreds_json["data"]["port"], hk_port);

    let (st_gtest, gtest_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/ports/{}/test", hk_port),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_gtest, StatusCode::OK);
    assert_eq!(gtest_json["data"]["group_id"], hk_grp_id);
    assert_eq!(gtest_json["data"]["listener_up"], true);
    assert!(gtest_json["data"]["http_ok"].is_boolean());
    assert!(gtest_json["data"]["socks5_ok"].is_boolean());

    // 9d. Manual delay-test on enabled group returns 200 with tested_count=4 (and passes expected_status)
    let (st_dt, dt_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/groups/{}/delay-test", hk_grp_id),
        Some(&token),
        Some(json!({ "timeout_ms": 800 })),
    )
    .await;
    assert_eq!(st_dt, StatusCode::OK, "delay-test failed: {:?}", dt_json);
    assert_eq!(dt_json["data"]["tested_count"], 4);

    // 9e. Disable group -> port stays allocated, delay-test returns 400 GROUP_DISABLED; re-enable -> works again
    let (st_dis, dis_json) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(st_dis, StatusCode::OK);
    assert_eq!(dis_json["data"]["group"]["enabled"], false);
    assert_eq!(dis_json["data"]["group"]["port"], hk_port);

    let (st_dt_dis, dt_dis_json) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/groups/{}/delay-test", hk_grp_id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_dt_dis, StatusCode::BAD_REQUEST);
    assert_eq!(dt_dis_json["error"]["code"], "GROUP_DISABLED");

    let (st_reen, reen_json) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(st_reen, StatusCode::OK);
    assert_eq!(reen_json["data"]["group"]["port"], hk_port);
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", hk_port)).await.is_ok());

    // 9f. Port conflict on PATCH & clearing description/expected_status with ""
    let (st_pconf, pconf_json) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        Some(json!({ "port": empty_port })),
    )
    .await;
    assert_eq!(st_pconf, StatusCode::CONFLICT);
    assert_eq!(pconf_json["error"]["code"], "GROUP_PORT_UNAVAILABLE");

    // 9g. Creating a disabled group still computes accurate member_count
    let (st_cdis, cdis_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "禁用香港测试",
            "group_type": "url-test",
            "enabled": false,
            "filter": { "regions": ["HK"], "exclude_notice": true }
        })),
    )
    .await;
    assert_eq!(st_cdis, StatusCode::OK);
    assert_eq!(cdis_json["data"]["group"]["member_count"], 4);

    // 10. Update group (including clearing expected_status via "") & delete group -> port released to free & audit logs recorded
    let (st_upd, upd_json) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        Some(json!({ "tolerance_ms": 80, "expected_status": "", "description": "" })),
    )
    .await;
    assert_eq!(st_upd, StatusCode::OK);
    assert_eq!(upd_json["data"]["group"]["tolerance_ms"], 80);
    assert!(upd_json["data"]["group"]["expected_status"].is_null());
    assert!(upd_json["data"]["group"]["description"].is_null());

    let (st_del, del_json) = send_json(
        &app,
        Method::DELETE,
        &format!("/api/v1/groups/{}", hk_grp_id),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st_del, StatusCode::OK);
    assert_eq!(del_json["data"]["released_port"], hk_port);
    assert_eq!(
        state.db.get_port_allocation(hk_port).unwrap().unwrap().status,
        "free"
    );

    let audits = state.db.list_audit_logs(50).unwrap();
    assert!(audits.iter().any(|a| a.action == "group.create"));
    assert!(audits.iter().any(|a| a.action == "group.update"));
    assert!(audits.iter().any(|a| a.action == "group.delete"));

    // 11. Concurrency / TOCTOU regression tests:
    // 11a. Two simultaneous POST /api/v1/groups with auto-allocated ports must serialize cleanly,
    //      allocate distinct ports, and both exist in Mihomo's running config.
    let (res_c1, res_c2) = tokio::join!(
        send_json(
            &app,
            Method::POST,
            "/api/v1/groups",
            Some(&token),
            Some(json!({
                "name": "并发分组A",
                "group_type": "url-test",
                "filter": { "regions": ["HK"], "exclude_notice": true }
            })),
        ),
        send_json(
            &app,
            Method::POST,
            "/api/v1/groups",
            Some(&token),
            Some(json!({
                "name": "并发分组B",
                "group_type": "fallback",
                "filter": { "regions": ["US"], "exclude_notice": true }
            })),
        ),
    );
    assert_eq!(res_c1.0, StatusCode::OK, "concurrent create A failed: {:?}", res_c1.1);
    assert_eq!(res_c2.0, StatusCode::OK, "concurrent create B failed: {:?}", res_c2.1);
    let port_c1 = res_c1.1["data"]["group"]["port"].as_u64().unwrap() as u16;
    let port_c2 = res_c2.1["data"]["group"]["port"].as_u64().unwrap() as u16;
    let mihomo_c1 = res_c1.1["data"]["group"]["mihomo_name"].as_str().unwrap().to_string();
    let mihomo_c2 = res_c2.1["data"]["group"]["mihomo_name"].as_str().unwrap().to_string();
    assert_ne!(port_c1, port_c2, "concurrent auto-allocated group ports must be distinct");
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port_c1)).await.is_ok(),
        "concurrent group A listener must be reachable"
    );
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port_c2)).await.is_ok(),
        "concurrent group B listener must be reachable"
    );
    let proxies_after_conc = state.mihomo.client().get_all_proxies().await.unwrap();
    assert!(proxies_after_conc.contains_key(&mihomo_c1));
    assert!(proxies_after_conc.contains_key(&mihomo_c2));

    // 11b. Two simultaneous POST /api/v1/groups with identical name: exactly one 200 OK, one 409 GROUP_NAME_EXISTS
    let (res_d1, res_d2) = tokio::join!(
        send_json(
            &app,
            Method::POST,
            "/api/v1/groups",
            Some(&token),
            Some(json!({
                "name": "并发同名测试",
                "group_type": "url-test",
                "filter": { "regions": ["HK"] }
            })),
        ),
        send_json(
            &app,
            Method::POST,
            "/api/v1/groups",
            Some(&token),
            Some(json!({
                "name": "并发同名测试",
                "group_type": "url-test",
                "filter": { "regions": ["HK"] }
            })),
        ),
    );
    let statuses = [res_d1.0, res_d2.0];
    assert!(
        statuses.contains(&StatusCode::OK) && statuses.contains(&StatusCode::CONFLICT),
        "expected one 200 and one 409 for concurrent duplicate name, got: {:?} / {:?}",
        res_d1,
        res_d2
    );
    let conflict_body = if res_d1.0 == StatusCode::CONFLICT { &res_d1.1 } else { &res_d2.1 };
    assert_eq!(conflict_body["error"]["code"], "GROUP_NAME_EXISTS");

    // 11c. Concurrent POST /api/v1/groups + background publish_from_db must not lose the new group in Mihomo
    let (res_bg_create, res_bg_pub) = tokio::join!(
        send_json(
            &app,
            Method::POST,
            "/api/v1/groups",
            Some(&token),
            Some(json!({
                "name": "并发同步不丢组",
                "group_type": "load-balance",
                "filter": { "regions": ["HK"] }
            })),
        ),
        state.mihomo.publish_from_db(&state.db, &state.auth, true),
    );
    assert_eq!(res_bg_create.0, StatusCode::OK, "create during bg publish failed: {:?}", res_bg_create.1);
    assert!(res_bg_pub.is_ok(), "bg publish_from_db failed: {:?}", res_bg_pub.err());
    let bg_port = res_bg_create.1["data"]["group"]["port"].as_u64().unwrap() as u16;
    let bg_mihomo = res_bg_create.1["data"]["group"]["mihomo_name"].as_str().unwrap().to_string();
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", bg_port)).await.is_ok(),
        "group created concurrently with publish_from_db must remain listening in Mihomo"
    );
    let proxies_after_bg = state.mihomo.client().get_all_proxies().await.unwrap();
    assert!(
        proxies_after_bg.contains_key(&bg_mihomo),
        "group created concurrently with publish_from_db must remain in Mihomo proxies"
    );

    state.mihomo.stop_process();
}

#[tokio::test]
async fn test_bypass_private_network_toggle_for_nodes_and_groups() {
    std::env::set_var("SUB_PROXY_ALLOW_LOCALHOST_FETCH", "1");

    let tmp = TempDir::new().unwrap();
    let ctrl_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ctrl_port = ctrl_sock.local_addr().unwrap().port();
    drop(ctrl_sock);

    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), ctrl_port);
    let (app, state) = build_app(cfg.clone(), true).await.unwrap();

    // Dedicated test port pools (distinct from other integration tests)
    state.db.set_setting("port_pool_start", "28800").unwrap();
    state.db.set_setting("port_pool_end", "28849").unwrap();
    state.db.set_setting("group_port_pool_start", "30800").unwrap();
    state.db.set_setting("group_port_pool_end", "30849").unwrap();
    state.db.set_setting("listen_ip", "127.0.0.1").unwrap();
    state.db.set_setting("proxy_auth_enabled", "false").unwrap();

    // Login as admin
    let (st_login, login_json) = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        Some(json!({"username":"admin","password":"test-admin-pass-12345"})),
    )
    .await;
    assert_eq!(st_login, StatusCode::OK);
    let token = login_json["data"]["bearer_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Local target HTTP server simulating a localhost / LAN service
    let target_app = Router::new().route("/ping", get(|| async { "local-ok" }));
    let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target_port = target_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(target_listener, target_app).await;
    });

    // Blackhole TCP listener used as the dummy SS upstream server so proxied requests fail fast
    let blackhole_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let blackhole_port = blackhole_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = blackhole_listener.accept().await {
            drop(stream);
        }
    });

    let sub_yaml = format!(
        r#"
proxies:
  - name: "香港 测试01"
    type: ss
    server: 127.0.0.1
    port: {}
    cipher: aes-128-gcm
    password: "test-password-123"
"#,
        blackhole_port
    );
    let body_a = Arc::new(RwLock::new((StatusCode::OK, sub_yaml)));
    let body_b = Arc::new(RwLock::new((StatusCode::OK, "proxies: []".to_string())));
    let mock_base = start_mock_sub_server(body_a, body_b).await;

    let sub = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "直连测试上游源".into(),
            sub_store_ref: format!("{}/sub-a", mock_base),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();

    // Sync synchronously to publish node listener
    let run = state
        .sync_service
        .run_single_sync_blocking(&sub.id, "manual", "apply", false)
        .await
        .unwrap();
    assert_eq!(run.status, "succeeded");
    assert_eq!(run.added_count, 1);

    let (st_nodes, nodes_resp) =
        send_json(&app, Method::GET, "/api/v1/nodes?page=1&page_size=20", Some(&token), None).await;
    assert_eq!(st_nodes, StatusCode::OK);
    let node_port = nodes_resp["data"]["items"][0]["local_port"]
        .as_u64()
        .unwrap() as u16;

    // Create a proxy group containing the node
    let (st_grp, grp_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/groups",
        Some(&token),
        Some(json!({
            "name": "直连测试分组",
            "group_type": "fallback",
            "filter": { "match_all": true }
        })),
    )
    .await;
    assert_eq!(st_grp, StatusCode::OK, "create group failed: {:?}", grp_resp);
    let group_port = grp_resp["data"]["group"]["port"].as_u64().unwrap() as u16;

    // Helper to send GET via HTTP or SOCKS5 proxy
    async fn fetch_via_proxy(proxy_url: &str, url: &str) -> Result<String, String> {
        let client = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(proxy_url).map_err(|e| e.to_string())?)
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("status {}", resp.status()));
        }
        resp.text().await.map_err(|e| e.to_string())
    }

    let local_ip_url = format!("http://127.0.0.1:{}/ping", target_port);
    let localhost_url = format!("http://localhost:{}/ping", target_port);

    // 1. Default: bypass_private_network = false -> both node and group route localhost to dummy SS proxy (fails)
    let (st_get, settings_json) =
        send_json(&app, Method::GET, "/api/v1/system/settings", Some(&token), None).await;
    assert_eq!(st_get, StatusCode::OK);
    assert_eq!(settings_json["data"]["bypass_private_network"], false);

    assert!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", node_port), &local_ip_url)
            .await
            .is_err(),
        "bypass=false 时节点代理访问 127.0.0.1 应走代理出站（被黑洞节点拒绝）"
    );
    assert!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", group_port), &local_ip_url)
            .await
            .is_err(),
        "bypass=false 时组代理访问 127.0.0.1 应走代理出站（被黑洞节点拒绝）"
    );

    // 2. Enable bypass_private_network = true -> hot reloads Mihomo; local traffic goes DIRECT on node & group
    let (st_patch_on, patch_on) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"bypass_private_network": true})),
    )
    .await;
    assert_eq!(st_patch_on, StatusCode::OK, "enable bypass failed: {:?}", patch_on);
    assert_eq!(patch_on["data"]["bypass_private_network"], true);

    // Node port (HTTP & SOCKS5h) -> 127.0.0.1 and localhost succeed via DIRECT
    assert_eq!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", node_port), &local_ip_url)
            .await
            .expect("bypass=true 时节点 HTTP 代理访问 127.0.0.1 应直连成功"),
        "local-ok"
    );
    assert_eq!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", node_port), &localhost_url)
            .await
            .expect("bypass=true 时节点 HTTP 代理访问 localhost 应直连成功"),
        "local-ok"
    );
    assert_eq!(
        fetch_via_proxy(&format!("socks5h://127.0.0.1:{}", node_port), &local_ip_url)
            .await
            .expect("bypass=true 时节点 SOCKS5 代理访问 127.0.0.1 应直连成功"),
        "local-ok"
    );

    // Group port (HTTP & SOCKS5h) -> 127.0.0.1 and localhost succeed via DIRECT
    assert_eq!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", group_port), &local_ip_url)
            .await
            .expect("bypass=true 时组 HTTP 代理访问 127.0.0.1 应直连成功"),
        "local-ok"
    );
    assert_eq!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", group_port), &localhost_url)
            .await
            .expect("bypass=true 时组 HTTP 代理访问 localhost 应直连成功"),
        "local-ok"
    );
    assert_eq!(
        fetch_via_proxy(&format!("socks5h://127.0.0.1:{}", group_port), &local_ip_url)
            .await
            .expect("bypass=true 时组 SOCKS5 代理访问 127.0.0.1 应直连成功"),
        "local-ok"
    );

    // Non-private IP (TEST-NET-2 198.51.100.1) still routes through IN-NAME -> dummy SS proxy (fails fast)
    assert!(
        fetch_via_proxy(
            &format!("http://127.0.0.1:{}", node_port),
            "http://198.51.100.1/"
        )
        .await
        .is_err(),
        "bypass=true 时公网地址仍应走节点代理出站"
    );
    assert!(
        fetch_via_proxy(
            &format!("http://127.0.0.1:{}", group_port),
            "http://198.51.100.1/"
        )
        .await
        .is_err(),
        "bypass=true 时公网地址仍应走分组代理出站"
    );

    // 3. Disable bypass_private_network = false -> reverts back to full proxy mode
    let (st_patch_off, patch_off) = send_json(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&token),
        Some(json!({"bypass_private_network": false})),
    )
    .await;
    assert_eq!(st_patch_off, StatusCode::OK, "disable bypass failed: {:?}", patch_off);
    assert_eq!(patch_off["data"]["bypass_private_network"], false);

    assert!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", node_port), &local_ip_url)
            .await
            .is_err(),
        "关闭开关后节点代理访问 127.0.0.1 应恢复走代理"
    );
    assert!(
        fetch_via_proxy(&format!("http://127.0.0.1:{}", group_port), &local_ip_url)
            .await
            .is_err(),
        "关闭开关后组代理访问 127.0.0.1 应恢复走代理"
    );

    state.mihomo.stop_process();
}
