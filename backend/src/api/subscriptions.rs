use crate::api::{AppState, AuthUser};
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::{CreateSubscriptionReq, SyncRequest, UpdateSubscriptionReq};
use crate::normalizer::parse_static_proxy_list;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct ParseStaticPreviewReq {
    pub content: String,
    #[serde(default = "default_static_proto")]
    pub default_protocol: String,
}

fn default_static_proto() -> String {
    "http".to_string()
}

fn validate_source_type(source_type: &str) -> AppResult<()> {
    match source_type {
        "direct_yaml" | "sub_store" | "static_list" => Ok(()),
        _ => Err(AppError::bad_request(
            "INVALID_SOURCE_TYPE",
            "来源类型仅支持 direct_yaml、sub_store 或 static_list",
        )),
    }
}

fn validate_static_protocol(proto: &str) -> AppResult<()> {
    let lower = proto.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "http" | "socks5") {
        Ok(())
    } else {
        Err(AppError::bad_request(
            "INVALID_STATIC_PROTOCOL",
            "静态代理默认协议仅支持 http 或 socks5",
        ))
    }
}

pub async fn parse_static_preview(
    _user: AuthUser,
    Json(req): Json<ParseStaticPreviewReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    validate_static_protocol(&req.default_protocol)?;
    let parsed = parse_static_proxy_list(&req.content, &req.default_protocol);
    Ok(ApiResponse::ok(json!({
        "valid_count": parsed.nodes.len(),
        "invalid_lines": parsed.invalid_lines,
        "protocols": parsed.protocols,
        "preview": parsed.preview,
    })))
}

#[derive(Debug, Deserialize)]
pub struct ListSubsQuery {
    #[serde(default)]
    pub include_deleted: bool,
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_page_size")]
    pub page_size: i64,
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_page_size")]
    pub page_size: i64,
}

fn default_page() -> i64 {
    1
}

fn default_page_size() -> i64 {
    20
}

pub async fn list_subscriptions(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListSubsQuery>,
) -> AppResult<Json<ApiResponse<crate::models::PaginatedResponse<crate::models::SubscriptionDto>>>> {
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 200);
    let res = state
        .db
        .list_subscription_dtos(q.include_deleted, page, page_size)?;
    Ok(ApiResponse::ok(res))
}

pub async fn create_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateSubscriptionReq>,
) -> AppResult<Json<ApiResponse<crate::models::SubscriptionDto>>> {
    if req.name.trim().is_empty() {
        return Err(AppError::bad_request("INVALID_NAME", "上游源名称不能为空"));
    }
    if req.sub_store_ref.trim().is_empty() {
        return Err(AppError::bad_request(
            "INVALID_REF",
            "上游源地址、静态代理列表或 Sub-Store 引用不能为空",
        ));
    }
    if let Some(ref st) = req.source_type {
        validate_source_type(st)?;
    }
    validate_static_protocol(&req.static_default_protocol)?;
    if req.source_type.as_deref() == Some("static_list") {
        let parsed = parse_static_proxy_list(&req.sub_store_ref, &req.static_default_protocol);
        if parsed.nodes.is_empty() {
            return Err(AppError::bad_request(
                "INVALID_STATIC_LIST",
                "静态代理列表中未解析到任何有效代理条目",
            ));
        }
    }
    if req.sync_interval_minutes < 5 || req.sync_interval_minutes > 10080 {
        return Err(AppError::bad_request(
            "INVALID_INTERVAL",
            "同步周期需在 5 到 10080 分钟之间",
        ));
    }

    let row = state.db.create_subscription(&req)?;
    let dto = state.db.subscription_to_dto(&row)?;
    state.db.record_audit(
        &user.username,
        "SUBSCRIPTION_CREATE",
        "subscription",
        Some(&row.id),
        "success",
        &format!("新增上游源: {} ({})", row.name, row.short_code),
    );
    Ok(ApiResponse::ok(dto))
}

pub async fn get_subscription(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<crate::models::SubscriptionDto>>> {
    let row = state
        .db
        .get_subscription(&id)?
        .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;
    let dto = state.db.subscription_to_dto(&row)?;
    Ok(ApiResponse::ok(dto))
}

pub async fn update_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Json(req): Json<UpdateSubscriptionReq>,
) -> AppResult<Json<ApiResponse<crate::models::SubscriptionDto>>> {
    let prev = state
        .db
        .get_subscription(&id)?
        .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;

    if let Some(ref st) = req.source_type {
        validate_source_type(st)?;
    }
    if let Some(ref proto) = req.static_default_protocol {
        validate_static_protocol(proto)?;
    }
    let effective_source_type = req
        .source_type
        .as_deref()
        .unwrap_or(&prev.source_type);
    if effective_source_type == "static_list" {
        if let Some(ref raw_list) = req.sub_store_ref {
            let proto = req
                .static_default_protocol
                .as_deref()
                .unwrap_or(&prev.static_default_protocol);
            let parsed = parse_static_proxy_list(raw_list, proto);
            if parsed.nodes.is_empty() {
                return Err(AppError::bad_request(
                    "INVALID_STATIC_LIST",
                    "静态代理列表中未解析到任何有效代理条目",
                ));
            }
        }
    }

    if let Some(interval) = req.sync_interval_minutes {
        if !(5..=10080).contains(&interval) {
            return Err(AppError::bad_request(
                "INVALID_INTERVAL",
                "同步周期需在 5 到 10080 分钟之间",
            ));
        }
    }

    let target_enabled = req.enabled.unwrap_or(prev.enabled);
    if prev.enabled != target_enabled && prev.deleted_at.is_none() {
        let settings = state.db.get_settings()?;
        let mut runnable = state.db.get_runnable_nodes_with_ports()?;
        if target_enabled {
            // Re-enabling upstream: include its active+enabled nodes that have allocated ports
            let sub_nodes = state.db.get_nodes_by_subscription(&id)?;
            for n in sub_nodes {
                if n.status == "ACTIVE" && n.enabled {
                    if let Some(alloc) = state.db.get_port_for_node(&n.id)? {
                        if alloc.status == "allocated" {
                            runnable.push((n, alloc.port));
                        }
                    }
                }
            }
            runnable.sort_by_key(|(_, p)| *p);
        } else {
            runnable.retain(|(n, _)| n.subscription_id != id);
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
        .update_subscription(&id, &req)?
        .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;

    let dto = state.db.subscription_to_dto(&updated)?;
    state.db.record_audit(
        &user.username,
        "SUBSCRIPTION_UPDATE",
        "subscription",
        Some(&updated.id),
        "success",
        &format!("更新上游源: {} (enabled={})", updated.name, updated.enabled),
    );
    Ok(ApiResponse::ok(dto))
}

pub async fn delete_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let sub = state
        .db
        .get_subscription(&id)?
        .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;
    if sub.deleted_at.is_some() {
        return Err(AppError::bad_request("ALREADY_DELETED", "上游源已被删除"));
    }

    // Two-phase: remove this upstream's listeners from Mihomo FIRST, soft-delete in DB only on success
    let settings = state.db.get_settings()?;
    let mut runnable: Vec<_> = state
        .db
        .get_runnable_nodes_with_ports()?
        .into_iter()
        .filter(|(n, _)| n.subscription_id != id)
        .collect();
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

    let deleted = state.db.soft_delete_subscription(&id)?;
    if !deleted {
        return Err(AppError::bad_request("ALREADY_DELETED", "上游源已被删除"));
    }
    state.db.record_audit(
        &user.username,
        "SUBSCRIPTION_SOFT_DELETE",
        "subscription",
        Some(&id),
        "success",
        &format!("软删除上游源: {}", sub.name),
    );
    Ok(ApiResponse::ok(json!({ "deleted": true, "id": id })))
}

pub async fn test_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<crate::fetcher::FetchTestResult>>> {
    let sub = state
        .db
        .get_subscription(&id)?
        .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;
    let result = state.sync_service.test_subscription(&sub).await;
    state.db.record_audit(
        &user.username,
        "SUBSCRIPTION_TEST",
        "subscription",
        Some(&id),
        if result.ok { "success" } else { "failed" },
        &format!(
            "测试上游源 {} 输出: ok={}, proxies={}",
            sub.name, result.ok, result.proxy_count
        ),
    );
    Ok(ApiResponse::ok(result))
}

pub async fn sync_subscription(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: Option<Json<SyncRequest>>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let req = body.map(|b| b.0).unwrap_or(SyncRequest {
        mode: "dry_run".to_string(),
        force_apply: false,
    });
    if req.mode != "dry_run" && req.mode != "apply" {
        return Err(AppError::bad_request(
            "INVALID_SYNC_MODE",
            "mode 仅支持 dry_run 或 apply",
        ));
    }

    let run_id = state.sync_service.spawn_single_sync(
        id.clone(),
        "manual".to_string(),
        req.mode.clone(),
        req.force_apply,
    )?;

    state.db.record_audit(
        &user.username,
        "SUBSCRIPTION_SYNC",
        "subscription",
        Some(&id),
        "accepted",
        &format!("触发单上游源同步: mode={}, sync_run_id={}", req.mode, run_id),
    );

    Ok(ApiResponse::ok(json!({
        "sync_run_id": run_id,
        "mode": req.mode,
        "status": "running"
    })))
}

pub async fn list_subscription_sync_runs(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> AppResult<Json<ApiResponse<crate::models::PaginatedResponse<crate::models::SyncRunRow>>>> {
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 100);
    let res = state.db.list_sync_runs(Some(&id), page, page_size)?;
    Ok(ApiResponse::ok(res))
}
