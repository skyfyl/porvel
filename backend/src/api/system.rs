use crate::api::{AppState, AuthUser};
use crate::auth::redact_error_message;
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::UpdateSettingsReq;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::net::IpAddr;
use std::time::Duration;

#[derive(Debug, Deserialize)]
pub struct LogsQuery {
    #[serde(default = "default_lines")]
    pub lines: usize,
}

fn default_lines() -> usize {
    120
}

async fn maybe_refresh_lan_ip(state: &AppState) {
    if state.cfg.detected_lan_ip == "127.0.0.1" {
        return;
    }
    if state.db.is_lan_ip_manual().unwrap_or(false) {
        return;
    }
    if let Ok(Some(detected)) = tokio::task::spawn_blocking(crate::config::detect_lan_ip).await {
        if let Ok(Some(old_ip)) = state.db.sync_detected_lan_ip(&detected) {
            tracing::info!(
                old_lan_ip = %old_ip,
                new_lan_ip = %detected,
                "Auto-updated LAN IP on status/settings refresh"
            );
        }
    }
}

pub async fn get_status(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    maybe_refresh_lan_ip(&state).await;
    let settings = state.db.get_settings()?;
    let mihomo_status = state.mihomo.runtime_status().await;

    // Optional Sub-Store reachability probe (non-fatal)
    let sub_store_healthy = probe_sub_store(&settings.sub_store_base_url).await;

    let counts = state.db.with_conn(|conn| {
        let sub_total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM subscriptions WHERE deleted_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        let sub_enabled: i64 = conn.query_row(
            "SELECT COUNT(*) FROM subscriptions WHERE deleted_at IS NULL AND enabled = 1",
            [],
            |r| r.get(0),
        )?;
        let nodes_active: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status = 'ACTIVE'",
            [],
            |r| r.get(0),
        )?;
        let nodes_missing: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status = 'MISSING'",
            [],
            |r| r.get(0),
        )?;
        let nodes_incompatible: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status = 'INCOMPATIBLE'",
            [],
            |r| r.get(0),
        )?;
        let nodes_ambiguous: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status = 'IDENTITY_AMBIGUOUS'",
            [],
            |r| r.get(0),
        )?;
        let ports_allocated: i64 = conn.query_row(
            "SELECT COUNT(*) FROM port_allocations WHERE status = 'allocated'",
            [],
            |r| r.get(0),
        )?;
        let ports_reserved: i64 = conn.query_row(
            "SELECT COUNT(*) FROM port_allocations WHERE status = 'reserved'",
            [],
            |r| r.get(0),
        )?;
        let ports_conflict: i64 = conn.query_row(
            "SELECT COUNT(*) FROM port_allocations WHERE status = 'conflict'",
            [],
            |r| r.get(0),
        )?;
        Ok(json!({
            "subscriptions_total": sub_total,
            "subscriptions_enabled": sub_enabled,
            "nodes_active": nodes_active,
            "nodes_missing": nodes_missing,
            "nodes_incompatible": nodes_incompatible,
            "nodes_ambiguous": nodes_ambiguous,
            "ports_allocated": ports_allocated,
            "ports_reserved": ports_reserved,
            "ports_conflict": ports_conflict,
            "port_pool_capacity": (settings.port_pool_end as i64 - settings.port_pool_start as i64 + 1).max(0)
        }))
    })?;

    Ok(ApiResponse::ok(json!({
        "api": {
            "status": "healthy",
            "bind_addr": state.cfg.bind_addr,
            "version": env!("CARGO_PKG_VERSION")
        },
        "system_state": settings.system_state,
        "lan_ip": settings.lan_ip,
        "listen_ip": settings.listen_ip,
        "mihomo": mihomo_status,
        "sub_store": {
            "base_url": settings.sub_store_base_url,
            "reachable": sub_store_healthy
        },
        "external_api": {
            "enabled": settings.external_api_enabled,
            "bind_addr": state.cfg.ext_bind_addr,
            "cooldown_count": state.proxy_pool.active_cooldown_count(),
            "docs_url": format!(
                "http://{}:{}/ext/v1/docs",
                settings.lan_ip,
                state.cfg.ext_bind_addr.rsplit(':').next().unwrap_or("8766")
            ),
            "openapi_url": format!(
                "http://{}:{}/ext/v1/openapi.json",
                settings.lan_ip,
                state.cfg.ext_bind_addr.rsplit(':').next().unwrap_or("8766")
            )
        },
        "counts": counts
    })))
}

async fn probe_sub_store(base_url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .no_proxy()
        .build()
    else {
        return false;
    };
    client.get(base_url).send().await.is_ok()
}

pub async fn list_config_revisions(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<Vec<crate::models::ConfigRevisionRow>>>> {
    let rows = state.db.list_config_revisions(50)?;
    Ok(ApiResponse::ok(rows))
}

pub async fn rollback_config_revision(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<crate::models::ConfigRevisionRow>>> {
    let rev = state.mihomo.rollback_to_revision(&state.db, &id).await?;
    state.db.record_audit(
        &user.username,
        "CONFIG_ROLLBACK",
        "config_revision",
        Some(&id),
        "success",
        &format!("回滚 Mihomo 配置成功，新记录 #{}", rev.revision),
    );
    Ok(ApiResponse::ok(rev))
}

pub async fn manual_reload(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiResponse<crate::mihomo::manager::PublishOutcome>>> {
    let outcome = state
        .mihomo
        .publish_from_db(&state.db, &state.auth, true)
        .await?;
    state.db.record_audit(
        &user.username,
        "MIHOMO_MANUAL_RELOAD",
        "config_revision",
        Some(&outcome.revision.id),
        "success",
        &format!(
            "管理员手动重载 Mihomo: revision=#{}, listeners={}",
            outcome.revision.revision, outcome.revision.listener_count
        ),
    );
    Ok(ApiResponse::ok(outcome))
}

pub async fn get_logs(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<LogsQuery>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let max_lines = q.lines.clamp(10, 500);
    let mihomo_log = read_redacted_tail(&state.cfg.mihomo_log_path(), max_lines);
    Ok(ApiResponse::ok(json!({
        "mihomo_lines": mihomo_log
    })))
}

fn read_redacted_tail(path: &std::path::Path, max_lines: usize) -> Vec<String> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return vec![];
    };
    let all: Vec<&str> = content.lines().collect();
    let start = all.len().saturating_sub(max_lines);
    all[start..]
        .iter()
        .map(|l| redact_error_message(l))
        .collect()
}

pub async fn get_audit_logs(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<Vec<crate::models::AuditLogRow>>>> {
    let rows = state.db.list_audit_logs(100)?;
    Ok(ApiResponse::ok(rows))
}

pub async fn get_settings(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<crate::models::SystemSettings>>> {
    maybe_refresh_lan_ip(&state).await;
    let s = state.db.get_settings()?;
    Ok(ApiResponse::ok(s))
}

pub async fn update_settings(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<UpdateSettingsReq>,
) -> AppResult<Json<ApiResponse<crate::models::SystemSettings>>> {
    let current = state.db.get_settings()?;
    let mut candidate = current.clone();

    // 1. Validate ALL fields atomically before writing anything to DB
    let new_start = req.port_pool_start.unwrap_or(current.port_pool_start);
    let new_end = req.port_pool_end.unwrap_or(current.port_pool_end);
    if new_start < 1024 || new_end <= new_start {
        return Err(AppError::bad_request(
            "INVALID_PORT_POOL",
            "端口池范围无效，起始端口需 >= 1024 且结束端口 > 起始端口",
        ));
    }
    let new_grp_start = req
        .group_port_pool_start
        .unwrap_or(current.group_port_pool_start);
    let new_grp_end = req
        .group_port_pool_end
        .unwrap_or(current.group_port_pool_end);
    if new_grp_start < 1024 || new_grp_end <= new_grp_start {
        return Err(AppError::bad_request(
            "INVALID_GROUP_PORT_POOL",
            "分组端口池范围无效，起始端口需 >= 1024 且结束端口 > 起始端口",
        ));
    }
    if !(new_grp_end < new_start || new_grp_start > new_end) {
        return Err(AppError::bad_request(
            "PORT_POOL_OVERLAP",
            "分组端口池与节点端口池不可重叠",
        ));
    }
    candidate.port_pool_start = new_start;
    candidate.port_pool_end = new_end;
    candidate.group_port_pool_start = new_grp_start;
    candidate.group_port_pool_end = new_grp_end;

    if let Some(v) = req.delete_grace_hours {
        if !(1..=720).contains(&v) {
            return Err(AppError::bad_request("INVALID_GRACE", "宽限期需在 1-720 小时"));
        }
        candidate.delete_grace_hours = v;
    }
    if let Some(v) = req.default_sync_interval_minutes {
        if !(5..=10080).contains(&v) {
            return Err(AppError::bad_request("INVALID_INTERVAL", "默认同步周期无效"));
        }
        candidate.default_sync_interval_minutes = v;
    }
    let mut need_reload = false;
    if let Some(ref ip) = req.listen_ip {
        let parsed: IpAddr = ip
            .parse()
            .map_err(|_| AppError::bad_request("INVALID_LISTEN_IP", "监听 IP 格式无效"))?;
        if !parsed.is_unspecified() && std::net::TcpListener::bind((parsed, 0)).is_err() {
            return Err(AppError::bad_request(
                "INVALID_LISTEN_IP",
                format!("监听 IP {} 不是本机可绑定的有效网卡地址", ip),
            ));
        }
        if ip != &current.listen_ip {
            need_reload = true;
        }
        candidate.listen_ip = ip.clone();
    }
    let mut lan_ip_manual_update: Option<bool> = None;
    if let Some(ref raw_ip) = req.lan_ip {
        let ip = raw_ip.trim();
        if ip.is_empty() || ip.eq_ignore_ascii_case("auto") {
            let detected = tokio::task::spawn_blocking(crate::config::detect_lan_ip)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| current.lan_ip.clone());
            candidate.lan_ip = detected;
            lan_ip_manual_update = Some(false);
        } else {
            if ip.parse::<IpAddr>().is_err() {
                return Err(AppError::bad_request("INVALID_LAN_IP", "LAN IP 格式无效"));
            }
            if ip != current.lan_ip {
                let live = tokio::task::spawn_blocking(crate::config::detect_lan_ip)
                    .await
                    .ok()
                    .flatten();
                lan_ip_manual_update = Some(live.as_deref() != Some(ip));
            }
            candidate.lan_ip = ip.to_string();
        }
    }
    if let Some(auth_en) = req.proxy_auth_enabled {
        if auth_en != current.proxy_auth_enabled {
            need_reload = true;
        }
        candidate.proxy_auth_enabled = auth_en;
    }
    if let Some(bypass) = req.bypass_private_network {
        if bypass != current.bypass_private_network {
            need_reload = true;
        }
        candidate.bypass_private_network = bypass;
    }
    if let Some(ext_en) = req.external_api_enabled {
        candidate.external_api_enabled = ext_en;
    }
    if let Some(ref wl) = req.external_api_ip_whitelist {
        let parsed = crate::net_acl::parse_whitelist(wl)
            .map_err(|msg| AppError::bad_request("INVALID_IP_WHITELIST", msg))?;
        if parsed.iter().any(|r| r.is_wildcard_all()) {
            return Err(AppError::bad_request(
                "WILDCARD_IP_WHITELIST_FORBIDDEN",
                "安全限制：外部 API 白名单禁止包含 0.0.0.0/0 或 ::/0 全通网段，请限定到局域网或具体 IP",
            ));
        }
        candidate.external_api_ip_whitelist = wl.trim().to_string();
    }
    if let Some(v) = req.external_api_cooldown_base_secs {
        if !(10..=3600).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_COOLDOWN_BASE",
                "基础冷却时长需在 10-3600 秒之间",
            ));
        }
        candidate.external_api_cooldown_base_secs = v;
    }
    if let Some(v) = req.external_api_cooldown_max_secs {
        if !(60..=86400).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_COOLDOWN_MAX",
                "最大冷却时长需在 60-86400 秒之间",
            ));
        }
        candidate.external_api_cooldown_max_secs = v;
    }
    if candidate.external_api_cooldown_max_secs < candidate.external_api_cooldown_base_secs {
        return Err(AppError::bad_request(
            "INVALID_COOLDOWN_RANGE",
            "最大冷却时长必须大于等于基础冷却时长",
        ));
    }
    if let Some(v) = req.external_api_failure_threshold {
        if !(1..=10).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_FAILURE_THRESHOLD",
                "失效冷却阈值需在 1-10 次之间",
            ));
        }
        candidate.external_api_failure_threshold = v;
    }
    if let Some(expose) = req.external_api_expose_proxy_credentials {
        candidate.external_api_expose_proxy_credentials = expose;
    }
    if let Some(v) = req.health_check_interval_minutes {
        if !(1..=1440).contains(&v) {
            return Err(AppError::bad_request("INVALID_HEALTH_INTERVAL", "健康检测周期需在 1-1440 分钟"));
        }
        candidate.health_check_interval_minutes = v;
    }
    if let Some(ref target) = req.health_check_target {
        if !target.starts_with("http://") && !target.starts_with("https://") {
            return Err(AppError::bad_request("INVALID_TARGET", "健康检测目标需为 http/https URL"));
        }
        candidate.health_check_target = target.clone();
    }
    if let Some(v) = req.drop_protection_threshold_pct {
        if !(0..=100).contains(&v) {
            return Err(AppError::bad_request("INVALID_THRESHOLD", "骤减保护阈值需在 0-100"));
        }
        candidate.drop_protection_threshold_pct = v;
    }
    if let Some(ref url) = req.sub_store_base_url {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(AppError::bad_request("INVALID_SUB_STORE_URL", "Sub-Store 地址无效"));
        }
        candidate.sub_store_base_url = url.clone();
    }
    if let Some(v) = req.log_retention_days {
        if !(1..=365).contains(&v) {
            return Err(AppError::bad_request("INVALID_RETENTION", "日志保留天数需在 1-365"));
        }
        candidate.log_retention_days = v;
    }
    if let Some(v) = req.backup_keep_count {
        if !(3..=200).contains(&v) {
            return Err(AppError::bad_request("INVALID_BACKUP_KEEP", "备份保留数量需在 3-200"));
        }
        candidate.backup_keep_count = v;
    }
    if let Some(ref st) = req.system_state {
        if st != "healthy" && st != "degraded" {
            return Err(AppError::bad_request("INVALID_STATE", "状态仅支持 healthy/degraded"));
        }
        candidate.system_state = st.clone();
    }
    if let Some(v) = req.connection_log_enabled {
        candidate.connection_log_enabled = v;
    }
    if let Some(v) = req.connection_log_retention_days {
        if !(1..=30).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_CONN_LOG_RETENTION",
                "连接日志保留天数需在 1-30 天之间",
            ));
        }
        candidate.connection_log_retention_days = v;
    }
    if let Some(v) = req.connection_log_max_rows {
        if !(10_000..=2_000_000).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_CONN_LOG_MAX_ROWS",
                "连接日志最大条数需在 10000-2000000 之间",
            ));
        }
        candidate.connection_log_max_rows = v;
    }
    if let Some(v) = req.connection_log_sample_interval_ms {
        if !(500..=5000).contains(&v) {
            return Err(AppError::bad_request(
                "INVALID_CONN_LOG_SAMPLE_INTERVAL",
                "连接日志采样间隔需在 500-5000 毫秒之间",
            ));
        }
        candidate.connection_log_sample_interval_ms = v;
    }
    if let Some(v) = req.connection_log_ignore_internal {
        candidate.connection_log_ignore_internal = v;
    }

    // 2. If listen_ip changed, validate & apply Mihomo FIRST before persisting to DB!
    if need_reload {
        let mut runnable = state.db.get_runnable_nodes_with_ports()?;
        let (pu, pp) = state.auth.proxy_credentials();
        state
            .mihomo
            .publish_candidate(
                &state.db,
                &mut runnable,
                &candidate,
                &state.auth.mihomo_secret(),
                &pu,
                &pp,
                false,
            )
            .await?;
    }

    // 3. Persist all validated settings atomically
    let now = chrono::Utc::now().to_rfc3339();
    state.db.with_conn(|conn| {
        let tx = conn.transaction()?;
        let pairs = [
            ("port_pool_start", candidate.port_pool_start.to_string()),
            ("port_pool_end", candidate.port_pool_end.to_string()),
            (
                "group_port_pool_start",
                candidate.group_port_pool_start.to_string(),
            ),
            (
                "group_port_pool_end",
                candidate.group_port_pool_end.to_string(),
            ),
            ("delete_grace_hours", candidate.delete_grace_hours.to_string()),
            (
                "default_sync_interval_minutes",
                candidate.default_sync_interval_minutes.to_string(),
            ),
            ("listen_ip", candidate.listen_ip.clone()),
            ("lan_ip", candidate.lan_ip.clone()),
            (
                "proxy_auth_enabled",
                if candidate.proxy_auth_enabled {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
            (
                "bypass_private_network",
                if candidate.bypass_private_network {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
            (
                "external_api_enabled",
                if candidate.external_api_enabled {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
            (
                "external_api_ip_whitelist",
                candidate.external_api_ip_whitelist.clone(),
            ),
            (
                "external_api_cooldown_base_secs",
                candidate.external_api_cooldown_base_secs.to_string(),
            ),
            (
                "external_api_cooldown_max_secs",
                candidate.external_api_cooldown_max_secs.to_string(),
            ),
            (
                "external_api_failure_threshold",
                candidate.external_api_failure_threshold.to_string(),
            ),
            (
                "external_api_expose_proxy_credentials",
                if candidate.external_api_expose_proxy_credentials {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
            (
                "health_check_interval_minutes",
                candidate.health_check_interval_minutes.to_string(),
            ),
            ("health_check_target", candidate.health_check_target.clone()),
            (
                "drop_protection_threshold_pct",
                candidate.drop_protection_threshold_pct.to_string(),
            ),
            ("sub_store_base_url", candidate.sub_store_base_url.clone()),
            ("log_retention_days", candidate.log_retention_days.to_string()),
            ("backup_keep_count", candidate.backup_keep_count.to_string()),
            ("system_state", candidate.system_state.clone()),
            (
                "connection_log_enabled",
                if candidate.connection_log_enabled {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
            (
                "connection_log_retention_days",
                candidate.connection_log_retention_days.to_string(),
            ),
            (
                "connection_log_max_rows",
                candidate.connection_log_max_rows.to_string(),
            ),
            (
                "connection_log_sample_interval_ms",
                candidate.connection_log_sample_interval_ms.to_string(),
            ),
            (
                "connection_log_ignore_internal",
                if candidate.connection_log_ignore_internal {
                    "true".to_string()
                } else {
                    "false".to_string()
                },
            ),
        ];
        for (k, v) in pairs {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![k, v, &now],
            )?;
        }
        if let Some(manual) = lan_ip_manual_update {
            tx.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('lan_ip_manual', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                rusqlite::params![if manual { "true" } else { "false" }, &now],
            )?;
        }
        tx.commit()?;
        Ok(())
    })?;

    state.db.record_audit(
        &user.username,
        "SETTINGS_UPDATE",
        "settings",
        None,
        "success",
        &format!(
            "更新系统设置 (listen_ip={}, proxy_auth_enabled={}, bypass_private_network={})",
            candidate.listen_ip, candidate.proxy_auth_enabled, candidate.bypass_private_network
        ),
    );

    let updated = state.db.get_settings()?;
    state.proxy_pool.refresh_from_settings(&updated);
    state.connection_collector.notify_settings_changed();
    Ok(ApiResponse::ok(updated))
}

pub async fn list_external_cooldowns(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<Vec<crate::proxy_pool::CooldownEntryDto>>>> {
    Ok(ApiResponse::ok(state.proxy_pool.list_active_cooldowns()))
}

pub async fn clear_external_cooldown(
    State(state): State<AppState>,
    user: AuthUser,
    Path(port_str): Path<String>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let cleared = if port_str.eq_ignore_ascii_case("all") {
        state.proxy_pool.clear_cooldown(None)
    } else {
        let port: u16 = port_str
            .parse()
            .map_err(|_| AppError::bad_request("INVALID_PORT", "端口参数必须为有效端口号或 all"))?;
        state.proxy_pool.clear_cooldown(Some(port))
    };
    state.db.record_audit(
        &user.username,
        "EXTERNAL_API_CLEAR_COOLDOWN",
        "proxy_pool",
        Some(&port_str),
        "success",
        &format!("管理员清除外部 API 代理冷却状态: target={}, cleared={}", port_str, cleared),
    );
    Ok(ApiResponse::ok(json!({
        "target": port_str,
        "cleared_count": cleared
    })))
}
