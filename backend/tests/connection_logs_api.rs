use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::http::{Method, Request, StatusCode};
use axum::routing::{delete, get};
use axum::{Json, Router};
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sub_proxy_server::config::AppConfig;
use sub_proxy_server::models::CreateSubscriptionReq;
use sub_proxy_server::{build_app, build_external_router};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt;

#[derive(Default)]
struct MockMihomoState {
    connections: Mutex<Vec<Value>>,
    get_count: AtomicUsize,
}

async fn start_mock_mihomo(state: Arc<MockMihomoState>) -> u16 {
    let s1 = state.clone();
    let s2 = state.clone();
    let s3 = state.clone();

    let app = Router::new()
        .route(
            "/connections",
            get(move || {
                let s = s1.clone();
                async move {
                    s.get_count.fetch_add(1, Ordering::SeqCst);
                    let conns = s.connections.lock().unwrap().clone();
                    Json(json!({
                        "downloadTotal": 123456,
                        "uploadTotal": 65432,
                        "memory": 33554432,
                        "connections": conns
                    }))
                }
            })
            .delete(move || {
                let s = s2.clone();
                async move {
                    s.connections.lock().unwrap().clear();
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/connections/:id",
            delete(move |AxumPath(id): AxumPath<String>| {
                let s = s3.clone();
                async move {
                    let mut guard = s.connections.lock().unwrap();
                    let before = guard.len();
                    guard.retain(|c| c.get("id").and_then(|v| v.as_str()) != Some(id.as_str()));
                    if guard.len() < before {
                        StatusCode::NO_CONTENT
                    } else {
                        StatusCode::NOT_FOUND
                    }
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    port
}

async fn send_req(
    app: &Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    cookie: Option<&str>,
    csrf: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = bearer {
        builder = builder.header("Authorization", format!("Bearer {}", tok));
    }
    if let Some(c) = cookie {
        builder = builder.header("Cookie", c);
    }
    if let Some(tok) = csrf {
        builder = builder.header("X-CSRF-Token", tok);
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
async fn test_connection_logs_api_auth_csrf_settings_active_history_stats_and_dormant() {
    let mock_state = Arc::new(MockMihomoState::default());
    let now_rfc3339 = Utc::now().to_rfc3339();
    *mock_state.connections.lock().unwrap() = vec![
        json!({
            "id": "conn-lan-1",
            "metadata": {
                "network": "tcp",
                "type": "HTTP Connect",
                "sourceIP": "192.168.1.25",
                "destinationIP": "104.18.7.192",
                "sourcePort": "54321",
                "destinationPort": "443",
                "inboundPort": "30000",
                "inboundName": "listener_30000",
                "host": "api.openai.com"
            },
            "upload": 1200,
            "download": 48000,
            "start": now_rfc3339,
            "chains": ["A01__HK02__9ab12c34", "GRP__11111111"]
        }),
        json!({
            "id": "conn-local-user-1",
            "metadata": {
                "network": "tcp",
                "type": "Socks5",
                "sourceIP": "127.0.0.1",
                "destinationIP": "140.82.121.4",
                "sourcePort": 55000,
                "destinationPort": 443,
                "inboundPort": 20001,
                "inboundName": "listener_20001",
                "host": "github.com"
            },
            "upload": 500,
            "download": 12000,
            "start": now_rfc3339,
            "chains": ["A01__HK02__9ab12c34"]
        }),
        json!({
            "id": "conn-internal-probe-1",
            "metadata": {
                "network": "tcp",
                "type": "HTTP",
                "sourceIP": "127.0.0.1",
                "destinationIP": "1.1.1.1",
                "sourcePort": 55001,
                "destinationPort": 80,
                "inboundPort": 20001,
                "inboundName": "listener_20001",
                "host": "cp.cloudflare.com"
            },
            "upload": 100,
            "download": 200,
            "start": now_rfc3339,
            "chains": ["A01__HK02__9ab12c34"]
        }),
    ];
    let mock_port = start_mock_mihomo(mock_state.clone()).await;

    let tmp = TempDir::new().unwrap();
    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), mock_port);
    let (app, state) = build_app(cfg.clone(), false).await.unwrap();
    let ext_app = build_external_router(state.clone());

    // Seed subscription, node, group, and port allocations for metadata resolution
    let sub = state
        .db
        .create_subscription(&CreateSubscriptionReq {
            name: "上游源A".into(),
            sub_store_ref: "https://example.com/sub.yaml".into(),
            source_type: Some("direct_yaml".into()),
            output_format: "mihomo".into(),
            static_default_protocol: "http".into(),
            enabled: true,
            sync_interval_minutes: 360,
        })
        .unwrap();
    state
        .db
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO nodes (
                    id, subscription_id, source_node_id, logical_key, config_fingerprint,
                    display_name, mihomo_name, protocol, server, server_port,
                    normalized_config, incompatible_reason, status, enabled,
                    first_seen_at, last_seen_at, missing_since, deleted_at, created_at, updated_at
                 ) VALUES ('n1', ?1, NULL, 'lk1', 'fp1', '香港 BGP-02', 'A01__HK02__9ab12c34',
                           'ss', '1.2.3.4', 443, '{}', NULL, 'ACTIVE', 1, ?2, ?2, NULL, NULL, ?2, ?2)",
                rusqlite::params![&sub.id, &now_rfc3339],
            )?;
            conn.execute(
                "INSERT INTO proxy_groups (
                    id, name, mihomo_name, group_type, enabled, filter_json,
                    created_at, updated_at
                 ) VALUES ('g1', '香港优选', 'GRP__11111111', 'url-test', 1, '{}', ?1, ?1)",
                rusqlite::params![&now_rfc3339],
            )?;
            conn.execute(
                "INSERT INTO port_allocations (port, node_id, status, allocated_at, updated_at)
                 VALUES (20001, 'n1', 'allocated', ?1, ?1)",
                rusqlite::params![&now_rfc3339],
            )?;
            conn.execute(
                "INSERT INTO port_allocations (port, group_id, status, allocated_at, updated_at)
                 VALUES (30000, 'g1', 'allocated', ?1, ?1)",
                rusqlite::params![&now_rfc3339],
            )?;
            Ok(())
        })
        .unwrap();

    // 1. Verify external router NEVER exposes connection log endpoints
    let mut ext_req = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/logs/connections/active")
        .body(Body::empty())
        .unwrap();
    ext_req
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            12345,
        ))));
    let ext_resp = ext_app.clone().oneshot(ext_req).await.unwrap();
    assert_eq!(ext_resp.status(), StatusCode::NOT_FOUND);

    // 2. Verify all 6 admin endpoints require authentication
    for (method, path) in [
        (Method::GET, "/api/v1/logs/connections/active"),
        (Method::DELETE, "/api/v1/logs/connections/active"),
        (Method::DELETE, "/api/v1/logs/connections/active/conn-lan-1"),
        (Method::GET, "/api/v1/logs/connections/history"),
        (Method::DELETE, "/api/v1/logs/connections/history"),
        (Method::GET, "/api/v1/logs/connections/stats"),
    ] {
        let (st, _) = send_req(&app, method, path, None, None, None, None).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "path {} must require auth", path);
    }

    // 3. Login to obtain Bearer token, session cookie, and CSRF token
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
    let session_cookie = login_resp
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|s| {
            s.split(';')
                .next()
                .filter(|kv| kv.starts_with("porvel_session="))
                .map(String::from)
        })
        .unwrap();
    let login_bytes = login_resp.into_body().collect().await.unwrap().to_bytes();
    let login_json: Value = serde_json::from_slice(&login_bytes).unwrap();
    let bearer = login_json["data"]["bearer_token"].as_str().unwrap().to_string();
    let csrf = login_json["data"]["csrf_token"].as_str().unwrap().to_string();

    // 4. Verify Cookie auth WITHOUT CSRF is rejected on DELETE endpoints
    let (st, body) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/history",
        None,
        Some(&session_cookie),
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "CSRF_TOKEN_INVALID");

    // 5. Verify default settings & validation ranges
    let (st, settings_resp) = send_req(
        &app,
        Method::GET,
        "/api/v1/system/settings",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(settings_resp["data"]["connection_log_enabled"], true);
    assert_eq!(settings_resp["data"]["connection_log_retention_days"], 7);
    assert_eq!(settings_resp["data"]["connection_log_max_rows"], 500000);
    assert_eq!(settings_resp["data"]["connection_log_sample_interval_ms"], 1000);
    assert_eq!(settings_resp["data"]["connection_log_ignore_internal"], true);

    for invalid_payload in [
        json!({"connection_log_retention_days": 0}),
        json!({"connection_log_retention_days": 31}),
        json!({"connection_log_max_rows": 9999}),
        json!({"connection_log_max_rows": 2000001}),
        json!({"connection_log_sample_interval_ms": 499}),
        json!({"connection_log_sample_interval_ms": 5001}),
    ] {
        let (st, _) = send_req(
            &app,
            Method::PATCH,
            "/api/v1/system/settings",
            Some(&bearer),
            None,
            None,
            Some(invalid_payload),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    // Set fast sample interval (500ms) so collector polls quickly in test
    let (st, _) = send_req(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&bearer),
        None,
        None,
        Some(json!({
            "connection_log_sample_interval_ms": 500,
            "connection_log_retention_days": 14,
            "connection_log_max_rows": 100000
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 6. Start collector and wait for first snapshot
    state.connection_collector.start();
    let mut got_active = false;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (st, body) = send_req(
            &app,
            Method::GET,
            "/api/v1/logs/connections/active",
            Some(&bearer),
            None,
            None,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        if body["data"]["active_count"].as_u64() == Some(3) {
            got_active = true;
            assert_eq!(body["data"]["mihomo_available"], true);
            assert_eq!(body["data"]["collector_enabled"], true);
            let items = body["data"]["items"].as_array().unwrap();
            let lan = items.iter().find(|i| i["id"] == "conn-lan-1").unwrap();
            assert_eq!(lan["inbound_port"], 30000);
            assert_eq!(lan["inbound_kind"], "group");
            assert_eq!(lan["group_name"], "香港优选");
            assert_eq!(lan["node_display_name"], "香港 BGP-02");
            assert_eq!(lan["subscription_name"], "上游源A");
            break;
        }
    }
    assert!(got_active, "Collector did not populate active connections");

    // Test active query filters
    let (st, filtered_active) = send_req(
        &app,
        Method::GET,
        "/api/v1/logs/connections/active?port=30000&search=openai",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(filtered_active["data"]["active_count"], 1);
    assert_eq!(filtered_active["data"]["items"][0]["id"], "conn-lan-1");

    // 7. Close single connection (using Cookie + CSRF!) and verify 404 on second close
    let (st, close_resp) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/active/conn-lan-1",
        None,
        Some(&session_cookie),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(close_resp["data"]["closed"], true);
    assert_eq!(close_resp["data"]["conn_id"], "conn-lan-1");

    let (st, nf_resp) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/active/conn-lan-1",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(nf_resp["error"]["code"], "CONNECTION_NOT_FOUND");

    // 8. Close all remaining connections
    let (st, close_all_resp) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/active",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(close_all_resp["data"]["closed"], true);
    assert!(close_all_resp["data"]["conn_id"].is_null());

    // Wait for collector to detect closures, then force flush on shutdown?
    // Actually wait for 1 sample tick (600ms) so collector sees 0 active connections, then test dormant toggle & flush!
    tokio::time::sleep(Duration::from_millis(700)).await;
    state.connection_collector.flush_on_shutdown().await;

    // 9. Verify history endpoint returns conn-lan-1 & conn-local-user-1 (internal probe filtered!)
    let (st, hist) = send_req(
        &app,
        Method::GET,
        "/api/v1/logs/connections/history?sort=download_desc&page=1&page_size=50",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(hist["data"]["total"], 2);
    let items = hist["data"]["items"].as_array().unwrap();
    assert_eq!(items[0]["conn_id"], "conn-lan-1");
    assert_eq!(items[0]["download_bytes"], 48000);
    assert_eq!(items[0]["group_name"], "香港优选");
    assert_eq!(items[1]["conn_id"], "conn-local-user-1");
    assert_eq!(items[1]["inbound_kind"], "node");

    // Verify stats endpoint
    let (st, stats) = send_req(
        &app,
        Method::GET,
        "/api/v1/logs/connections/stats",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(stats["data"]["total_connections"], 2);
    assert_eq!(stats["data"]["total_upload_bytes"], 1700);
    assert_eq!(stats["data"]["total_download_bytes"], 60000);
    assert_eq!(stats["data"]["unique_source_ips"], 2);
    assert_eq!(stats["data"]["db_total_rows"], 2);
    assert_eq!(stats["data"]["retention_days"], 14);
    assert_eq!(stats["data"]["max_rows"], 100000);
    assert_eq!(stats["data"]["collector_enabled"], true);
    assert_eq!(stats["data"]["top_sources"].as_array().unwrap().len(), 2);
    assert_eq!(stats["data"]["top_ports"].as_array().unwrap().len(), 2);

    // 10. Verify clear history + audit log entries
    let (st, clear_resp) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/history",
        None,
        Some(&session_cookie),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(clear_resp["data"]["deleted_rows"], 2);

    let audit_logs = state.db.list_audit_logs(20).unwrap();
    let actions: Vec<&str> = audit_logs.iter().map(|a| a.action.as_str()).collect();
    assert!(actions.contains(&"CONNECTION_CLOSE"));
    assert!(actions.contains(&"CONNECTION_CLOSE_ALL"));
    assert!(actions.contains(&"CONNECTION_LOGS_CLEAR"));

    // 11. Verify dormant mode (`connection_log_enabled = false`) on-demand passthrough with 500ms cache
    let (st, _) = send_req(
        &app,
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&bearer),
        None,
        None,
        Some(json!({"connection_log_enabled": false})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    *mock_state.connections.lock().unwrap() = vec![json!({
        "id": "ondemand-1",
        "metadata": {
            "network": "tcp",
            "type": "HTTP Connect",
            "sourceIP": "192.168.1.99",
            "destinationIP": "8.8.8.8",
            "sourcePort": "40000",
            "destinationPort": "443",
            "inboundPort": "30000",
            "inboundName": "listener_30000",
            "host": "example.org"
        },
        "upload": 100,
        "download": 200,
        "start": Utc::now().to_rfc3339(),
        "chains": ["A01__HK02__9ab12c34", "GRP__11111111"]
    })];

    let before_calls = mock_state.get_count.load(Ordering::SeqCst);
    let (st1, od1) = send_req(
        &app,
        Method::GET,
        "/api/v1/logs/connections/active",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    let (st2, od2) = send_req(
        &app,
        Method::GET,
        "/api/v1/logs/connections/active",
        Some(&bearer),
        None,
        None,
        None,
    )
    .await;
    let after_calls = mock_state.get_count.load(Ordering::SeqCst);
    assert_eq!(st1, StatusCode::OK);
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(od1["data"]["collector_enabled"], false);
    assert_eq!(od1["data"]["active_count"], 1);
    assert_eq!(od2["data"]["items"][0]["id"], "ondemand-1");
    assert_eq!(
        after_calls - before_calls,
        1,
        "500ms on-demand cache should coalesce back-to-back /active requests"
    );
}

#[tokio::test]
async fn test_close_connection_returns_503_when_mihomo_unavailable() {
    let closed_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let unused_port = closed_sock.local_addr().unwrap().port();
    drop(closed_sock);

    let tmp = TempDir::new().unwrap();
    let cfg = AppConfig::for_test(tmp.path().to_path_buf(), unused_port);
    let (app, _) = build_app(cfg, false).await.unwrap();

    let (st, login_json) = send_req(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        None,
        Some(json!({"username":"admin","password":"test-admin-pass-12345"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let bearer = login_json["data"]["bearer_token"].as_str().unwrap();

    let (st, body) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/active/some-id",
        Some(bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "MIHOMO_UNAVAILABLE");

    let (st, body) = send_req(
        &app,
        Method::DELETE,
        "/api/v1/logs/connections/active",
        Some(bearer),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "MIHOMO_UNAVAILABLE");
}
