use crate::api::{AppState, AuthUser};
use crate::db::connection_logs::{
    ConnectionHistoryQuery, ConnectionHistorySort, ConnectionLogFilter,
};
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::{
    ActiveConnectionsSnapshot, ConnectionLogDto, ConnectionStatsDto, PaginatedResponse,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::json;

fn deserialize_empty_as_none_u16<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    match opt.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => s
            .parse::<u16>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

fn deserialize_empty_as_none_i64<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    match opt.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => s
            .parse::<i64>()
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct ActiveConnectionsQuery {
    #[serde(default, deserialize_with = "deserialize_empty_as_none_u16")]
    pub port: Option<u16>,
    pub source_ip: Option<String>,
    pub search: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ConnectionHistoryParams {
    pub from: Option<String>,
    pub to: Option<String>,
    #[serde(default, deserialize_with = "deserialize_empty_as_none_u16")]
    pub inbound_port: Option<u16>,
    pub inbound_kind: Option<String>,
    pub source_ip: Option<String>,
    pub network: Option<String>,
    pub search: Option<String>,
    pub sort: Option<String>,
    #[serde(default, deserialize_with = "deserialize_empty_as_none_i64")]
    pub page: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_empty_as_none_i64")]
    pub page_size: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ConnectionStatsParams {
    pub from: Option<String>,
    pub to: Option<String>,
    #[serde(default, deserialize_with = "deserialize_empty_as_none_u16")]
    pub inbound_port: Option<u16>,
    pub inbound_kind: Option<String>,
    pub source_ip: Option<String>,
    pub network: Option<String>,
    pub search: Option<String>,
}

fn parse_time_range(from: Option<&str>, to: Option<&str>) -> AppResult<(i64, i64)> {
    let now_ms = Utc::now().timestamp_millis();
    let to_ms = match to.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => DateTime::parse_from_rfc3339(raw)
            .map(|dt| dt.timestamp_millis())
            .map_err(|_| {
                AppError::bad_request("INVALID_TIME_RANGE", "结束时间 to 必须为有效的 RFC3339 格式")
            })?,
        None => now_ms,
    };
    let from_ms = match from.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => DateTime::parse_from_rfc3339(raw)
            .map(|dt| dt.timestamp_millis())
            .map_err(|_| {
                AppError::bad_request("INVALID_TIME_RANGE", "起始时间 from 必须为有效的 RFC3339 格式")
            })?,
        None => to_ms.saturating_sub(24 * 3_600 * 1_000),
    };
    if from_ms > to_ms {
        return Err(AppError::bad_request(
            "INVALID_TIME_RANGE",
            "起始时间 from 不能晚于结束时间 to",
        ));
    }
    Ok((from_ms, to_ms))
}

fn build_filter(
    from: Option<&str>,
    to: Option<&str>,
    inbound_port: Option<u16>,
    inbound_kind: Option<String>,
    source_ip: Option<String>,
    network: Option<String>,
    search: Option<String>,
) -> AppResult<ConnectionLogFilter> {
    let (from_ms, to_ms) = parse_time_range(from, to)?;

    let inbound_kind = inbound_kind
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if let Some(ref kind) = inbound_kind {
        if !matches!(kind.as_str(), "node" | "group" | "unknown") {
            return Err(AppError::bad_request(
                "INVALID_INBOUND_KIND",
                "inbound_kind 仅支持 node / group / unknown",
            ));
        }
    }

    let network = network
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if let Some(ref net) = network {
        if !matches!(net.as_str(), "tcp" | "udp") {
            return Err(AppError::bad_request(
                "INVALID_NETWORK",
                "network 仅支持 tcp / udp",
            ));
        }
    }

    Ok(ConnectionLogFilter {
        from_ms: Some(from_ms),
        to_ms: Some(to_ms),
        inbound_port,
        inbound_kind,
        source_ip: source_ip.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        network,
        search: search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
    })
}

/// `GET /api/v1/logs/connections/active`
pub async fn get_active_connections(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ActiveConnectionsQuery>,
) -> AppResult<Json<ApiResponse<ActiveConnectionsSnapshot>>> {
    let snapshot = state
        .connection_collector
        .get_active_snapshot(q.port, q.source_ip.as_deref(), q.search.as_deref())
        .await;
    Ok(ApiResponse::ok(snapshot))
}

/// `DELETE /api/v1/logs/connections/active`
pub async fn close_all_connections(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    state
        .mihomo
        .client()
        .close_all_connections()
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "Failed to close all Mihomo connections");
            AppError::service_unavailable(
                "MIHOMO_UNAVAILABLE",
                "Mihomo Controller 不可达，无法断开活跃连接",
            )
        })?;

    state.db.record_audit(
        &user.username,
        "CONNECTION_CLOSE_ALL",
        "connection",
        None,
        "success",
        "管理员断开全部活跃客户端连接",
    );

    Ok(ApiResponse::ok(json!({
        "closed": true,
        "conn_id": serde_json::Value::Null
    })))
}

/// `DELETE /api/v1/logs/connections/active/:conn_id`
pub async fn close_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(conn_id): Path<String>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let closed = state
        .mihomo
        .client()
        .close_connection(&conn_id)
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, conn_id = %conn_id, "Failed to close Mihomo connection");
            AppError::service_unavailable(
                "MIHOMO_UNAVAILABLE",
                "Mihomo Controller 不可达，无法断开指定连接",
            )
        })?;

    if !closed {
        return Err(AppError::not_found(
            "CONNECTION_NOT_FOUND",
            "指定连接已关闭或不存在",
        ));
    }

    state.db.record_audit(
        &user.username,
        "CONNECTION_CLOSE",
        "connection",
        Some(&conn_id),
        "success",
        &format!("管理员断开活跃连接 {}", conn_id),
    );

    Ok(ApiResponse::ok(json!({
        "closed": true,
        "conn_id": conn_id
    })))
}

/// `GET /api/v1/logs/connections/history`
pub async fn get_connection_history(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ConnectionHistoryParams>,
) -> AppResult<Json<ApiResponse<PaginatedResponse<ConnectionLogDto>>>> {
    let filter = build_filter(
        q.from.as_deref(),
        q.to.as_deref(),
        q.inbound_port,
        q.inbound_kind,
        q.source_ip,
        q.network,
        q.search,
    )?;
    let sort = ConnectionHistorySort::parse(q.sort.as_deref()).map_err(|_| {
        AppError::bad_request(
            "INVALID_SORT",
            "sort 仅支持 closed_at_desc / download_desc / upload_desc / duration_desc",
        )
    })?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 200);

    let store = state.connection_logs.clone();
    let query = ConnectionHistoryQuery {
        filter,
        sort,
        page,
        page_size,
    };
    let result = tokio::task::spawn_blocking(move || store.query_history(&query))
        .await
        .map_err(|e| AppError::internal(format!("查询历史连接任务失败: {}", e)))??;

    Ok(ApiResponse::ok(result))
}

/// `GET /api/v1/logs/connections/stats`
pub async fn get_connection_stats(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ConnectionStatsParams>,
) -> AppResult<Json<ApiResponse<ConnectionStatsDto>>> {
    let filter = build_filter(
        q.from.as_deref(),
        q.to.as_deref(),
        q.inbound_port,
        q.inbound_kind,
        q.source_ip,
        q.network,
        q.search,
    )?;
    let settings = state.db.get_settings()?;
    let port_labels = state.connection_collector.port_labels_snapshot();
    let dropped_log_count = state.connection_collector.dropped_log_count();

    let store = state.connection_logs.clone();
    let agg = tokio::task::spawn_blocking(move || store.query_stats(&filter, &port_labels))
        .await
        .map_err(|e| AppError::internal(format!("统计连接日志任务失败: {}", e)))??;

    Ok(ApiResponse::ok(ConnectionStatsDto {
        total_connections: agg.total_connections,
        total_upload_bytes: agg.total_upload_bytes,
        total_download_bytes: agg.total_download_bytes,
        unique_source_ips: agg.unique_source_ips,
        db_total_rows: agg.db_total_rows,
        db_file_size_bytes: agg.db_file_size_bytes,
        retention_days: settings.connection_log_retention_days,
        max_rows: settings.connection_log_max_rows,
        collector_enabled: settings.connection_log_enabled,
        dropped_log_count,
        top_sources: agg.top_sources,
        top_ports: agg.top_ports,
    }))
}

/// `DELETE /api/v1/logs/connections/history`
pub async fn clear_connection_history(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    state.connection_collector.clear_pending_queue();
    let store = state.connection_logs.clone();
    let deleted_rows = tokio::task::spawn_blocking(move || store.clear_all())
        .await
        .map_err(|e| AppError::internal(format!("清空连接日志任务失败: {}", e)))??;

    state.db.record_audit(
        &user.username,
        "CONNECTION_LOGS_CLEAR",
        "connection_logs",
        None,
        "success",
        &format!("管理员清空全部历史连接日志 (deleted_rows={})", deleted_rows),
    );

    Ok(ApiResponse::ok(json!({
        "deleted_rows": deleted_rows
    })))
}
