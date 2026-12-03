use crate::api::{AppState, AuthUser};
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::{BatchNodesReq, HealthCheckReq, PatchNodeReq};
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct ListNodesQuery {
    pub subscription_id: Option<String>,
    pub protocol: Option<String>,
    pub region: Option<String>,
    pub udp: Option<String>,
    pub status: Option<String>,
    pub enabled: Option<bool>,
    pub search: Option<String>,
    pub sort: Option<String>,
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_page_size")]
    pub page_size: i64,
}

#[derive(Debug, Deserialize)]
pub struct ListNodeRegionsQuery {
    pub subscription_id: Option<String>,
}

fn default_page() -> i64 {
    1
}

fn default_page_size() -> i64 {
    50
}

pub async fn list_nodes(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListNodesQuery>,
) -> AppResult<Json<ApiResponse<crate::models::PaginatedResponse<crate::models::NodeDto>>>> {
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 200);
    let res = state.db.query_nodes_dto(
        q.subscription_id.as_deref(),
        q.protocol.as_deref(),
        q.region.as_deref(),
        q.udp.as_deref(),
        q.status.as_deref(),
        q.enabled,
        q.search.as_deref(),
        q.sort.as_deref(),
        page,
        page_size,
    )?;
    Ok(ApiResponse::ok(res))
}

pub async fn list_node_regions(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListNodeRegionsQuery>,
) -> AppResult<Json<ApiResponse<Vec<crate::models::RegionOptionDto>>>> {
    let regions = state.db.list_node_regions(q.subscription_id.as_deref())?;
    Ok(ApiResponse::ok(regions))
}

pub async fn get_node(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<crate::models::NodeDto>>> {
    let dto = state
        .db
        .get_node_dto(&id)?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;
    Ok(ApiResponse::ok(dto))
}

pub async fn patch_node(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(req): Json<PatchNodeReq>,
) -> AppResult<Json<ApiResponse<crate::models::NodeDto>>> {
    let prev = state
        .db
        .get_node(&id)?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;

    if let Some(ref rs) = req.resolve_status {
        if prev.status != "IDENTITY_AMBIGUOUS" {
            return Err(AppError::bad_request(
                "INVALID_STATUS_TRANSITION",
                "仅支持对 IDENTITY_AMBIGUOUS 状态节点执行身份确认操作",
            ));
        }
        if rs != "ACTIVE" && rs != "DELETED" {
            return Err(AppError::bad_request(
                "INVALID_RESOLVE_STATUS",
                "resolve_status 仅支持 ACTIVE 或 DELETED",
            ));
        }
    }

    let target_enabled = req.enabled.unwrap_or(prev.enabled);
    let target_status = req.resolve_status.as_deref().unwrap_or(&prev.status);
    let should_apply = req.apply_now.unwrap_or(true);

    let sub_enabled = state
        .db
        .get_subscription(&prev.subscription_id)?
        .map(|s| s.enabled && s.deleted_at.is_none())
        .unwrap_or(false);

    let mut newly_planned_port: Option<u16> = None;
    let runtime_changed =
        prev.enabled != target_enabled || prev.status != target_status;

    if should_apply && runtime_changed && sub_enabled {
        let settings = state.db.get_settings()?;
        let mut runnable: Vec<_> = state
            .db
            .get_runnable_nodes_with_ports()?
            .into_iter()
            .filter(|(n, _)| n.id != id)
            .collect();

        if target_status == "ACTIVE" && target_enabled {
            let owned = state.mihomo.active_ports_snapshot();
            let mut extra = std::collections::HashSet::new();
            let plan = crate::port_allocator::PortAllocator::plan_ports_in_memory(
                &state.db,
                &settings,
                std::slice::from_ref(&id),
                &owned,
                &mut extra,
            )?;
            if let Some(&port) = plan.node_ports.get(&id) {
                newly_planned_port = Some(port);
                let mut candidate_node = prev.clone();
                candidate_node.enabled = target_enabled;
                candidate_node.status = target_status.to_string();
                if let Some(ref name) = req.display_name {
                    if !name.trim().is_empty() {
                        candidate_node.display_name = name.trim().to_string();
                    }
                }
                runnable.push((candidate_node, port));
                runnable.sort_by_key(|(_, p)| *p);
            }
        }

        let (pu, pp) = state.auth.proxy_credentials();
        state
            .mihomo
            .publish_candidate(
                &state.db,
                &mut runnable,
                &settings,
                &state.auth.mihomo_secret(),
                &pu,
                &pp,
                false,
            )
            .await?;
    }

    let updated = state
        .db
        .patch_node(
            &id,
            req.enabled,
            req.display_name.as_deref(),
            req.resolve_status.as_deref(),
        )?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;

    if updated.status == "ACTIVE" && prev.status == "IDENTITY_AMBIGUOUS" {
        let settings = state.db.get_settings()?;
        let owned = state.mihomo.active_ports_snapshot();
        if let Some(port) = newly_planned_port {
            let now = chrono::Utc::now().to_rfc3339();
            state.db.with_conn(|conn| {
                let mut map = std::collections::HashMap::new();
                map.insert(id.clone(), port);
                let tx = conn.transaction()?;
                crate::port_allocator::PortAllocator::commit_port_plan_in_tx(
                    &tx,
                    &map,
                    &[],
                    &[],
                    &[],
                    settings.delete_grace_hours,
                    &now,
                )?;
                tx.commit()?;
                Ok(())
            })?;
        } else {
            let _ = crate::port_allocator::PortAllocator::ensure_port_for_node(
                &state.db,
                &settings,
                &id,
                &owned,
            )?;
        }
    } else if updated.status == "DELETED" {
        let _ = crate::port_allocator::PortAllocator::release_port_for_deleted_node(&state.db, &id);
    }

    let dto = state
        .db
        .get_node_dto(&id)?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;

    state.db.record_audit(
        &user.username,
        "NODE_PATCH",
        "node",
        Some(&id),
        "success",
        &format!(
            "更新节点 {}: status={}, enabled={}, name={}",
            updated.mihomo_name, updated.status, updated.enabled, updated.display_name
        ),
    );
    Ok(ApiResponse::ok(dto))
}

pub async fn batch_update_nodes(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<BatchNodesReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    if req.node_ids.is_empty() {
        return Err(AppError::bad_request("EMPTY_NODE_IDS", "未选择任何节点"));
    }

    let mut rev_id = None;
    if req.apply_now {
        let settings = state.db.get_settings()?;
        let id_set: std::collections::HashSet<&str> =
            req.node_ids.iter().map(|s| s.as_str()).collect();
        let mut runnable: Vec<_> = state
            .db
            .get_runnable_nodes_with_ports()?
            .into_iter()
            .filter(|(n, _)| req.enabled || !id_set.contains(n.id.as_str()))
            .collect();

        if req.enabled {
            let existing_ids: std::collections::HashSet<String> =
                runnable.iter().map(|(n, _)| n.id.clone()).collect();
            for nid in &req.node_ids {
                if existing_ids.contains(nid) {
                    continue;
                }
                if let Some(mut node) = state.db.get_node(nid)? {
                    if node.status == "ACTIVE" {
                        let sub_ok = state
                            .db
                            .get_subscription(&node.subscription_id)?
                            .map(|s| s.enabled && s.deleted_at.is_none())
                            .unwrap_or(false);
                        if sub_ok {
                            if let Some(alloc) = state.db.get_port_for_node(nid)? {
                                if alloc.status == "allocated" {
                                    node.enabled = true;
                                    runnable.push((node, alloc.port));
                                }
                            }
                        }
                    }
                }
            }
            runnable.sort_by_key(|(_, p)| *p);
        }

        let (pu, pp) = state.auth.proxy_credentials();
        let outcome = state
            .mihomo
            .publish_candidate(
                &state.db,
                &mut runnable,
                &settings,
                &state.auth.mihomo_secret(),
                &pu,
                &pp,
                false,
            )
            .await?;
        rev_id = Some(outcome.revision.id);
    }

    let updated = state
        .db
        .batch_set_nodes_enabled(&req.node_ids, req.enabled)?;

    state.db.record_audit(
        &user.username,
        "NODE_BATCH_UPDATE",
        "node",
        None,
        "success",
        &format!("批量更新 {} 个节点 enabled={}", updated, req.enabled),
    );
    Ok(ApiResponse::ok(json!({
        "updated_count": updated,
        "enabled": req.enabled,
        "revision_id": rev_id
    })))
}

pub async fn health_check_node(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Option<Json<HealthCheckReq>>,
) -> AppResult<Json<ApiResponse<crate::models::NodeHealthCheckRow>>> {
    let _ = state
        .db
        .get_node(&id)?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;
    let check_egress = body.map(|b| b.0.check_egress).unwrap_or(true);
    let res = state
        .health_checker
        .check_node(&id, check_egress)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    state.db.record_audit(
        &user.username,
        "NODE_HEALTH_CHECK",
        "node",
        Some(&id),
        "success",
        &format!(
            "节点检测: listener={}, proxy={}, latency={:?}ms",
            res.listener_status, res.proxy_status, res.latency_ms
        ),
    );
    Ok(ApiResponse::ok(res))
}

pub async fn get_node_history(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<Vec<crate::models::NodeHistoryRow>>>> {
    let _ = state
        .db
        .get_node(&id)?
        .ok_or_else(|| AppError::not_found("NODE_NOT_FOUND", "节点不存在"))?;
    let rows = state.db.get_node_history(&id, 100)?;
    Ok(ApiResponse::ok(rows))
}
