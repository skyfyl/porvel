use crate::api::{AppState, AuthUser};
use crate::error::{ApiResponse, AppResult};
use crate::models::{BatchHealthCheckReq, BatchUdpCheckReq};
use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Deserialize)]
pub struct HealthChecksQuery {
    pub node_id: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_limit() -> i64 {
    100
}

pub async fn health_summary(
    State(state): State<AppState>,
    _user: AuthUser,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let summary = state.db.with_conn(|conn| {
        let total_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status != 'DELETED'",
            [],
            |r| r.get(0),
        )?;
        let active_nodes: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status = 'ACTIVE' AND n.enabled = 1 AND s.enabled = 1",
            [],
            |r| r.get(0),
        )?;
        let listener_up: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (
                SELECT h.node_id, h.listener_status, MAX(h.checked_at)
                FROM node_health_checks h
                JOIN nodes n ON h.node_id = n.id
                JOIN subscriptions s ON n.subscription_id = s.id
                WHERE s.deleted_at IS NULL AND n.status != 'DELETED'
                GROUP BY h.node_id
             ) WHERE listener_status = 'listener_up'",
            [],
            |r| r.get(0),
        )?;
        let proxy_ok: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (
                SELECT h.node_id, h.proxy_status, MAX(h.checked_at)
                FROM node_health_checks h
                JOIN nodes n ON h.node_id = n.id
                JOIN subscriptions s ON n.subscription_id = s.id
                WHERE s.deleted_at IS NULL AND n.status != 'DELETED'
                GROUP BY h.node_id
             ) WHERE proxy_status = 'proxy_connectivity_ok'",
            [],
            |r| r.get(0),
        )?;
        let proxy_failed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (
                SELECT h.node_id, h.proxy_status, MAX(h.checked_at)
                FROM node_health_checks h
                JOIN nodes n ON h.node_id = n.id
                JOIN subscriptions s ON n.subscription_id = s.id
                WHERE s.deleted_at IS NULL AND n.status != 'DELETED'
                GROUP BY h.node_id
             ) WHERE proxy_status = 'proxy_failed'",
            [],
            |r| r.get(0),
        )?;
        let avg_latency: Option<f64> = conn.query_row(
            "SELECT AVG(latency_ms) FROM (
                SELECT h.node_id, h.latency_ms, MAX(h.checked_at)
                FROM node_health_checks h
                JOIN nodes n ON h.node_id = n.id
                JOIN subscriptions s ON n.subscription_id = s.id
                WHERE s.deleted_at IS NULL AND n.status != 'DELETED' AND h.latency_ms IS NOT NULL
                GROUP BY h.node_id
             )",
            [],
            |r| r.get(0),
        )?;
        let udp_ok_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status != 'DELETED' AND n.udp_ok = 1",
            [],
            |r| r.get(0),
        )?;
        let udp_failed_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM nodes n JOIN subscriptions s ON n.subscription_id = s.id WHERE s.deleted_at IS NULL AND n.status != 'DELETED' AND n.udp_ok = 0",
            [],
            |r| r.get(0),
        )?;
        Ok(json!({
            "total_nodes": total_nodes,
            "active_runnable_nodes": active_nodes,
            "latest_listener_up": listener_up,
            "latest_proxy_ok": proxy_ok,
            "latest_proxy_failed": proxy_failed,
            "udp_ok_count": udp_ok_count,
            "udp_failed_count": udp_failed_count,
            "avg_latency_ms": avg_latency.map(|v| v.round() as i64)
        }))
    })?;

    Ok(ApiResponse::ok(summary))
}

pub async fn batch_health_check(
    State(state): State<AppState>,
    user: AuthUser,
    body: Option<Json<BatchHealthCheckReq>>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let req = body.map(|b| b.0).unwrap_or(BatchHealthCheckReq {
        node_ids: None,
        subscription_id: None,
        limit: Some(20),
        check_egress: true,
    });

    let node_ids: Vec<String> = if let Some(ids) = req.node_ids {
        ids
    } else {
        let runnable = state.db.get_runnable_nodes_with_ports()?;
        let lim = req.limit.unwrap_or(20).clamp(1, 300);
        runnable
            .into_iter()
            .filter(|(n, _)| {
                req.subscription_id
                    .as_deref()
                    .map(|sid| n.subscription_id == sid)
                    .unwrap_or(true)
            })
            .take(lim)
            .map(|(n, _)| n.id)
            .collect()
    };

    let sem = Arc::new(Semaphore::new(12));
    let mut handles = Vec::with_capacity(node_ids.len());
    for nid in node_ids {
        let hc = state.health_checker.clone();
        let sem_c = sem.clone();
        let check_egress = req.check_egress;
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.ok()?;
            hc.check_node(&nid, check_egress).await.ok()
        }));
    }

    let mut checks = Vec::new();
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;
    let mut udp_ok_count = 0usize;
    for h in handles {
        if let Ok(Some(row)) = h.await {
            if row.proxy_status == "proxy_connectivity_ok" {
                ok_count += 1;
            } else {
                fail_count += 1;
            }
            if row.udp_ok == Some(true) {
                udp_ok_count += 1;
            }
            checks.push(row);
        }
    }

    state.db.record_audit(
        &user.username,
        "HEALTH_BATCH_CHECK",
        "health",
        None,
        "success",
        &format!(
            "批量健康检测完成: ok={}, failed={}, udp_ok={}",
            ok_count, fail_count, udp_ok_count
        ),
    );

    Ok(ApiResponse::ok(json!({
        "checked": checks.len(),
        "proxy_ok_count": ok_count,
        "proxy_failed_count": fail_count,
        "udp_ok_count": udp_ok_count,
        "results": checks
    })))
}

pub async fn batch_udp_check(
    State(state): State<AppState>,
    user: AuthUser,
    body: Option<Json<BatchUdpCheckReq>>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let req = body.map(|b| b.0).unwrap_or_default();

    let node_ids: Vec<String> = if let Some(ids) = req.node_ids {
        ids
    } else {
        let rows = state.db.query_runnable_proxies_with_health()?;
        let lim = req.limit.unwrap_or(300).clamp(1, 500);
        rows.into_iter()
            .filter(|r| {
                req.subscription_id
                    .as_deref()
                    .map(|sid| r.subscription_id == sid)
                    .unwrap_or(true)
            })
            .filter(|r| !req.only_untested || r.udp_ok.is_none())
            .take(lim)
            .map(|r| r.node_id)
            .collect()
    };

    let sem = Arc::new(Semaphore::new(24));
    let mut handles = Vec::with_capacity(node_ids.len());
    for nid in node_ids {
        let hc = state.health_checker.clone();
        let sem_c = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.ok()?;
            hc.check_node_udp_only(&nid).await.ok()
        }));
    }

    let mut results = Vec::new();
    let mut udp_ok_count = 0usize;
    let mut udp_failed_count = 0usize;
    let mut skipped_count = 0usize;
    for h in handles {
        if let Ok(Some(row)) = h.await {
            match row.udp_ok {
                Some(true) => udp_ok_count += 1,
                Some(false) => udp_failed_count += 1,
                None => skipped_count += 1,
            }
            results.push(row);
        }
    }

    state.db.record_audit(
        &user.username,
        "HEALTH_BATCH_UDP_CHECK",
        "health",
        None,
        "success",
        &format!(
            "批量 UDP 检测完成: checked={}, udp_ok={}, udp_failed={}, skipped={}",
            results.len(),
            udp_ok_count,
            udp_failed_count,
            skipped_count
        ),
    );

    Ok(ApiResponse::ok(json!({
        "checked": results.len(),
        "udp_ok_count": udp_ok_count,
        "udp_failed_count": udp_failed_count,
        "skipped_count": skipped_count,
        "results": results
    })))
}

pub async fn list_health_checks(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<HealthChecksQuery>,
) -> AppResult<Json<ApiResponse<Vec<crate::models::NodeHealthCheckRow>>>> {
    let rows = state
        .db
        .list_recent_health_checks(q.node_id.as_deref(), q.limit.clamp(1, 500))?;
    Ok(ApiResponse::ok(rows))
}
