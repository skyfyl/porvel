use crate::api::{AppState, AuthUser};
use crate::config::{AppConfig, CookieSecureMode};
use crate::error::{ApiResponse, AppResult};
use axum::extract::State;
use axum::http::header::{HeaderValue, SET_COOKIE};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct LoginReq {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct SetupReq {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordReq {
    pub old_password: String,
    pub new_password: String,
}

fn should_set_secure_cookie(cfg: &AppConfig, req_headers: &HeaderMap) -> bool {
    match cfg.cookie_secure {
        CookieSecureMode::Always => true,
        CookieSecureMode::Never => false,
        CookieSecureMode::Auto => req_headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|raw| raw.split(',').next())
            .map(|proto| proto.trim().eq_ignore_ascii_case("https"))
            .unwrap_or(false),
    }
}

fn build_session_headers(token: &str, csrf_token: &str, secure: bool) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let secure_attr = if secure { "; Secure" } else { "" };
    let session_cookie = format!(
        "porvel_session={}; HttpOnly; SameSite=Strict; Path=/; Max-Age=86400{}",
        token, secure_attr
    );
    let csrf_cookie = format!(
        "porvel_csrf={}; SameSite=Strict; Path=/; Max-Age=86400{}",
        csrf_token, secure_attr
    );
    headers.append(SET_COOKIE, HeaderValue::from_str(&session_cookie).unwrap());
    headers.append(SET_COOKIE, HeaderValue::from_str(&csrf_cookie).unwrap());
    headers
}

pub async fn setup_status(
    State(state): State<AppState>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let settings = state.db.get_settings().ok();
    let public_host = state
        .cfg
        .public_host
        .clone()
        .or_else(|| settings.map(|s| s.lan_ip))
        .unwrap_or_else(|| state.cfg.detected_lan_ip.clone());

    Ok(ApiResponse::ok(json!({
        "needs_setup": !state.auth.is_setup_completed(),
        "version": env!("CARGO_PKG_VERSION"),
        "public_host": public_host,
        "brand": "Porvel"
    })))
}

pub async fn complete_setup(
    State(state): State<AppState>,
    req_headers: HeaderMap,
    Json(req): Json<SetupReq>,
) -> AppResult<impl IntoResponse> {
    let (token, info) = state.auth.complete_setup(&req.username, &req.password)?;
    state.db.record_audit(
        &info.username,
        "AUTH_SETUP",
        "admin",
        Some(&info.username),
        "success",
        "管理员完成首次启动初始化向导",
    );

    let secure = should_set_secure_cookie(&state.cfg, &req_headers);
    let headers = build_session_headers(&token, &info.csrf_token, secure);

    Ok((
        headers,
        ApiResponse::ok(json!({
            "username": info.username,
            "csrf_token": info.csrf_token,
            "bearer_token": token,
            "expires_at": info.expires_at.to_rfc3339()
        })),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    req_headers: HeaderMap,
    Json(req): Json<LoginReq>,
) -> AppResult<impl IntoResponse> {
    let (token, info) = state.auth.verify_login(&req.username, &req.password)?;
    state.db.record_audit(
        &info.username,
        "AUTH_LOGIN",
        "session",
        None,
        "success",
        "管理员登录成功",
    );

    let secure = should_set_secure_cookie(&state.cfg, &req_headers);
    let headers = build_session_headers(&token, &info.csrf_token, secure);

    Ok((
        headers,
        ApiResponse::ok(json!({
            "username": info.username,
            "csrf_token": info.csrf_token,
            "bearer_token": token,
            "expires_at": info.expires_at.to_rfc3339()
        })),
    ))
}

pub async fn logout(
    State(state): State<AppState>,
    req_headers: HeaderMap,
    user: AuthUser,
) -> AppResult<impl IntoResponse> {
    state.auth.revoke_session(&user.token);
    state.db.record_audit(
        &user.username,
        "AUTH_LOGOUT",
        "session",
        None,
        "success",
        "管理员退出登录",
    );

    let secure_attr = if should_set_secure_cookie(&state.cfg, &req_headers) {
        "; Secure"
    } else {
        ""
    };
    let mut headers = HeaderMap::new();
    for cookie in [
        format!(
            "porvel_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{}",
            secure_attr
        ),
        format!(
            "porvel_csrf=; SameSite=Strict; Path=/; Max-Age=0{}",
            secure_attr
        ),
        format!(
            "sub_proxy_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{}",
            secure_attr
        ),
        format!(
            "sub_proxy_csrf=; SameSite=Strict; Path=/; Max-Age=0{}",
            secure_attr
        ),
    ] {
        headers.append(SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    }
    Ok((headers, ApiResponse::ok(json!({ "logged_out": true }))))
}

pub async fn me(user: AuthUser) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    Ok(ApiResponse::ok(json!({
        "authenticated": true,
        "username": user.username,
        "csrf_token": user.csrf_token
    })))
}

pub async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<ChangePasswordReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    state
        .auth
        .change_password(&req.old_password, &req.new_password)?;
    state.db.record_audit(
        &user.username,
        "AUTH_CHANGE_PASSWORD",
        "admin",
        Some(&user.username),
        "success",
        "管理员修改登录密码",
    );
    Ok(ApiResponse::ok(json!({ "changed": true })))
}

pub async fn rotate_proxy_credentials(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let settings = state.db.get_settings()?;
    let mut runnable = state.db.get_runnable_nodes_with_ports()?;
    let (new_u, new_p) = crate::auth::AuthManager::generate_proxy_credentials();

    // Two-phase: validate & apply new credentials to Mihomo FIRST, commit secrets.json ONLY on success
    let outcome = state
        .mihomo
        .publish_candidate(
            &state.db,
            &mut runnable,
            &settings,
            &state.auth.mihomo_secret(),
            &new_u,
            &new_p,
            false,
        )
        .await?;

    state.auth.set_proxy_credentials(new_u, new_p)?;

    state.db.record_audit(
        &user.username,
        "ROTATE_PROXY_CREDENTIALS",
        "mihomo",
        Some(&outcome.revision.id),
        "success",
        "轮换代理认证凭据并热重载 Mihomo 配置",
    );
    Ok(ApiResponse::ok(json!({
        "rotated": true,
        "revision_id": outcome.revision.id,
        "revision": outcome.revision.revision
    })))
}
