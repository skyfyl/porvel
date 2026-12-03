pub mod auth;
pub mod connections;
pub mod external;
pub mod groups;
pub mod health;
pub mod nodes;
pub mod ports;
pub mod subscriptions;
pub mod sync;
pub mod system;

use crate::auth::AuthManager;
use crate::config::AppConfig;
use crate::connection_collector::ConnectionCollector;
use crate::db::connection_logs::ConnectionLogStore;
use crate::db::Database;
use crate::error::AppError;
use crate::health_checker::HealthChecker;
use crate::mihomo::manager::SharedMihomoManager;
use crate::proxy_pool::ProxyPoolService;
use crate::sync_service::SyncService;
use axum::async_trait;
use axum::extract::FromRequestParts;
use axum::http::header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderName, Method};
use axum::routing::{delete, get, post};
use axum::Router;
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
pub struct AppState {
    pub cfg: AppConfig,
    pub db: Database,
    pub connection_logs: ConnectionLogStore,
    pub connection_collector: Arc<ConnectionCollector>,
    pub auth: Arc<AuthManager>,
    pub mihomo: SharedMihomoManager,
    pub sync_service: Arc<SyncService>,
    pub health_checker: Arc<HealthChecker>,
    pub proxy_pool: Arc<ProxyPoolService>,
    pub group_mutation_lock: Arc<tokio::sync::Mutex<()>>,
}

/// Authenticated admin user extracted from either Bearer token or HttpOnly Session Cookie (+ CSRF check for writes).
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub username: String,
    pub csrf_token: String,
    pub token: String,
}

#[async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // 1. Check Authorization: Bearer <token>
        if let Some(auth_header) = parts.headers.get(AUTHORIZATION) {
            if let Ok(auth_str) = auth_header.to_str() {
                if let Some(token) = auth_str.strip_prefix("Bearer ").map(str::trim) {
                    if let Some(info) = state.auth.validate_session(token) {
                        return Ok(AuthUser {
                            username: info.username,
                            csrf_token: info.csrf_token,
                            token: token.to_string(),
                        });
                    }
                    return Err(AppError::unauthorized(
                        "INVALID_TOKEN",
                        "认证令牌无效或已过期，请重新登录",
                    ));
                }
            }
        }

        // 2. Check HttpOnly Cookie: porvel_session=<token> (with fallback to legacy sub_proxy_session=<token>)
        let mut porvel_token: Option<String> = None;
        let mut legacy_token: Option<String> = None;
        if let Some(cookie_header) = parts.headers.get(COOKIE) {
            if let Ok(cookie_str) = cookie_header.to_str() {
                for part in cookie_str.split(';') {
                    let trimmed = part.trim();
                    if let Some(val) = trimmed.strip_prefix("porvel_session=") {
                        let v = val.trim();
                        if !v.is_empty() {
                            porvel_token = Some(v.to_string());
                        }
                    } else if let Some(val) = trimmed.strip_prefix("sub_proxy_session=") {
                        let v = val.trim();
                        if !v.is_empty() {
                            legacy_token = Some(v.to_string());
                        }
                    }
                }
            }
        }
        let session_token = porvel_token.or(legacy_token);

        let Some(token) = session_token else {
            return Err(AppError::unauthorized(
                "AUTH_REQUIRED",
                "需要管理员登录认证",
            ));
        };

        let Some(info) = state.auth.validate_session(&token) else {
            return Err(AppError::unauthorized(
                "SESSION_EXPIRED",
                "登录会话已过期，请重新登录",
            ));
        };

        // 3. Enforce CSRF header on state-changing HTTP methods when authenticating via cookie
        if !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
            let csrf_hdr = parts
                .headers
                .get("x-csrf-token")
                .and_then(|v| v.to_str().ok())
                .map(str::trim);
            if csrf_hdr != Some(info.csrf_token.as_str()) {
                return Err(AppError::forbidden(
                    "CSRF_TOKEN_INVALID",
                    "CSRF 校验失败，请刷新页面后重试",
                ));
            }
        }

        Ok(AuthUser {
            username: info.username,
            csrf_token: info.csrf_token,
            token,
        })
    }
}

pub fn build_router(state: AppState) -> Router {
    let api_v1 = Router::new()
        // Auth
        .route("/auth/setup-status", get(auth::setup_status))
        .route("/auth/setup", post(auth::complete_setup))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/auth/change-password", post(auth::change_password))
        .route(
            "/auth/rotate-proxy-credentials",
            post(auth::rotate_proxy_credentials),
        )
        // Subscriptions
        .route(
            "/subscriptions",
            get(subscriptions::list_subscriptions).post(subscriptions::create_subscription),
        )
        .route(
            "/subscriptions/parse-static-preview",
            post(subscriptions::parse_static_preview),
        )
        .route(
            "/subscriptions/:id",
            get(subscriptions::get_subscription)
                .patch(subscriptions::update_subscription)
                .delete(subscriptions::delete_subscription),
        )
        .route(
            "/subscriptions/:id/test",
            post(subscriptions::test_subscription),
        )
        .route(
            "/subscriptions/:id/sync",
            post(subscriptions::sync_subscription),
        )
        .route(
            "/subscriptions/:id/sync-runs",
            get(subscriptions::list_subscription_sync_runs),
        )
        // Nodes
        .route("/nodes", get(nodes::list_nodes))
        .route("/nodes/regions", get(nodes::list_node_regions))
        .route("/nodes/batch", post(nodes::batch_update_nodes))
        .route(
            "/nodes/:id",
            get(nodes::get_node).patch(nodes::patch_node),
        )
        .route("/nodes/:id/health-check", post(nodes::health_check_node))
        .route("/nodes/:id/history", get(nodes::get_node_history))
        // Ports
        .route("/ports", get(ports::list_ports))
        .route("/ports/batch-test", post(ports::batch_test_ports))
        .route("/ports/:port", get(ports::get_port))
        .route("/ports/:port/test", post(ports::test_port))
        .route("/ports/:port/reassign", post(ports::reassign_port))
        .route("/ports/:port/credentials", post(ports::reveal_port_credentials))
        // Proxy Groups
        .route(
            "/groups",
            get(groups::list_groups).post(groups::create_group),
        )
        .route("/groups/preview", post(groups::preview_group))
        .route(
            "/groups/:id",
            get(groups::get_group)
                .patch(groups::update_group)
                .delete(groups::delete_group),
        )
        .route("/groups/:id/runtime", get(groups::get_group_runtime))
        .route("/groups/:id/delay-test", post(groups::delay_test_group))
        // Sync
        .route("/sync", post(sync::sync_all))
        .route("/sync-runs", get(sync::list_sync_runs))
        .route("/sync-runs/:id", get(sync::get_sync_run))
        // Health
        .route("/health/summary", get(health::health_summary))
        .route("/health/batch-check", post(health::batch_health_check))
        .route("/health/batch-udp-check", post(health::batch_udp_check))
        .route("/health/checks", get(health::list_health_checks))
        // System
        .route("/system/status", get(system::get_status))
        .route("/system/config-revisions", get(system::list_config_revisions))
        .route(
            "/system/config-revisions/:id/rollback",
            post(system::rollback_config_revision),
        )
        .route("/system/reload", post(system::manual_reload))
        .route("/system/logs", get(system::get_logs))
        .route("/system/audit-logs", get(system::get_audit_logs))
        .route(
            "/system/settings",
            get(system::get_settings).patch(system::update_settings),
        )
        .route(
            "/system/external-api/cooldowns",
            get(system::list_external_cooldowns),
        )
        .route(
            "/system/external-api/cooldowns/:port",
            delete(system::clear_external_cooldown),
        )
        // Client Connection Logs (Admin-only, never exposed on external :8766 router)
        .route(
            "/logs/connections/active",
            get(connections::get_active_connections).delete(connections::close_all_connections),
        )
        .route(
            "/logs/connections/active/:conn_id",
            delete(connections::close_connection),
        )
        .route(
            "/logs/connections/history",
            get(connections::get_connection_history).delete(connections::clear_connection_history),
        )
        .route(
            "/logs/connections/stats",
            get(connections::get_connection_stats),
        );

    let mut allowed_origins: Vec<HeaderValue> = [
        "http://127.0.0.1:8765",
        "http://localhost:8765",
        "http://127.0.0.1:5173",
        "http://localhost:5173",
    ]
    .iter()
    .filter_map(|o| HeaderValue::from_str(o).ok())
    .collect();
    if let Some(admin_port) = crate::config::parse_port_from_addr(&state.cfg.bind_addr) {
        for dynamic_origin in [
            format!("http://127.0.0.1:{}", admin_port),
            format!("http://localhost:{}", admin_port),
        ] {
            if let Ok(val) = HeaderValue::from_str(&dynamic_origin) {
                if !allowed_origins.contains(&val) {
                    allowed_origins.push(val);
                }
            }
        }
    }
    for extra in &state.cfg.allowed_origins {
        if let Ok(val) = HeaderValue::from_str(extra) {
            if !allowed_origins.contains(&val) {
                allowed_origins.push(val);
            }
        }
    }
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            AUTHORIZATION,
            CONTENT_TYPE,
            HeaderName::from_static("x-csrf-token"),
        ])
        .allow_credentials(true);

    let mut router = Router::new()
        .nest("/api/v1", api_v1)
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state.clone())
        .layer(cors);

    if state.cfg.frontend_dist_dir.exists() {
        let index_html = state.cfg.frontend_dist_dir.join("index.html");
        let serve = ServeDir::new(&state.cfg.frontend_dist_dir)
            .not_found_service(ServeFile::new(index_html));
        router = router.fallback_service(serve);
    } else {
        #[cfg(feature = "embed-frontend")]
        {
            router = router.fallback(serve_embedded_frontend);
        }
    }

    router
}

#[cfg(feature = "embed-frontend")]
#[derive(rust_embed::RustEmbed)]
#[folder = "../frontend/dist"]
struct EmbeddedFrontend;

#[cfg(feature = "embed-frontend")]
async fn serve_embedded_frontend(uri: axum::http::Uri) -> axum::response::Response {
    use axum::body::Body;
    use axum::http::{header, Response, StatusCode};

    let raw_path = uri.path().trim_start_matches('/');
    let requested = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if requested == "api" || requested.starts_with("api/") {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("Not Found"))
            .unwrap();
    }

    let (asset_path, asset) = match EmbeddedFrontend::get(requested) {
        Some(file) => (requested, file),
        None => match EmbeddedFrontend::get("index.html") {
            Some(index) => ("index.html", index),
            None => {
                return Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .body(Body::from("Frontend assets not found"))
                    .unwrap();
            }
        },
    };

    let mime = mime_guess::from_path(asset_path).first_or_octet_stream();
    let cache_control = if asset_path == "index.html" {
        "no-cache"
    } else if asset_path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, cache_control)
        .body(Body::from(asset.data.into_owned()))
        .unwrap()
}
