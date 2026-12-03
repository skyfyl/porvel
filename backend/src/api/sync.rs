use crate::api::{AppState, AuthUser};
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::SyncRequest;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct ListSyncRunsQuery {
    pub subscription_id: Option<String>,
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

pub async fn sync_all(
    State(state): State<AppState>,
    user: AuthUser,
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

    let run_id =
        state
            .sync_service
            .spawn_all_sync("manual".to_string(), req.mode.clone(), req.force_apply)?;

    state.db.record_audit(
        &user.username,
        "SYNC_ALL",
        "sync_run",
        Some(&run_id),
        "accepted",
        &format!("触发全量上游源同步: mode={}, sync_run_id={}", req.mode, run_id),
    );

    Ok(ApiResponse::ok(json!({
        "sync_run_id": run_id,
        "mode": req.mode,
        "status": "running"
    })))
}

pub async fn list_sync_runs(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListSyncRunsQuery>,
) -> AppResult<Json<ApiResponse<crate::models::PaginatedResponse<crate::models::SyncRunRow>>>> {
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 100);
    let res = state
        .db
        .list_sync_runs(q.subscription_id.as_deref(), page, page_size)?;
    Ok(ApiResponse::ok(res))
}

pub async fn get_sync_run(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<crate::models::SyncRunRow>>> {
    let row = state
        .db
        .get_sync_run(&id)?
        .ok_or_else(|| AppError::not_found("SYNC_RUN_NOT_FOUND", "同步记录不存在"))?;
    Ok(ApiResponse::ok(row))
}
