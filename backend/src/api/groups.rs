use crate::api::{AppState, AuthUser};
use crate::db::Database;
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::*;
use crate::port_allocator::PortAllocator;
use crate::proxy_groups::{
    effective_test_url, make_group_mihomo_name, normalize_filter, resolve_group_members,
    validate_group_params, validate_test_url,
};
use crate::proxy_pool::resolve_node_region;
use axum::extract::{Path, State};
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
}

fn build_proxy_urls(
    settings: &SystemSettings,
    port: Option<u16>,
) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let Some(p) = port else {
        return (None, None, None, None);
    };
    let is_wildcard = settings.listen_ip.is_empty()
        || settings.listen_ip == "0.0.0.0"
        || settings.listen_ip == "::";
    let local_host = if is_wildcard {
        "127.0.0.1"
    } else {
        settings.listen_ip.as_str()
    };
    let lan_host = if is_wildcard {
        settings.lan_ip.as_str()
    } else {
        settings.listen_ip.as_str()
    };
    let local_hp = format_host_port(local_host, p);
    let lan_hp = format_host_port(lan_host, p);
    (
        Some(format!("http://{}", local_hp)),
        Some(format!("socks5://{}", local_hp)),
        Some(format!("http://{}", lan_hp)),
        Some(format!("socks5://{}", lan_hp)),
    )
}

fn extract_last_delay(proxy_val: &Value) -> (bool, Option<u64>, Option<String>) {
    let alive = proxy_val
        .get("alive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let last_entry = proxy_val
        .get("history")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last());
    let delay = last_entry
        .and_then(|e| e.get("delay"))
        .and_then(|d| d.as_u64())
        .filter(|&d| d > 0);
    let tested_at = last_entry
        .and_then(|e| e.get("time"))
        .and_then(|t| t.as_str())
        .map(String::from);
    (alive || delay.is_some(), delay, tested_at)
}

#[allow(clippy::too_many_arguments)]
fn build_group_dto(
    group: &ProxyGroupRow,
    port: Option<u16>,
    member_count: usize,
    settings: &SystemSettings,
    mihomo_proxies: Option<&HashMap<String, Value>>,
    display_name_by_mihomo: &HashMap<String, String>,
) -> ProxyGroupDto {
    let (local_http, local_socks5, lan_http, lan_socks5) = build_proxy_urls(settings, port);
    let (mihomo_available, runtime_now, runtime_now_display_name, runtime_now_delay_ms, runtime_alive_count) =
        if let Some(proxies_map) = mihomo_proxies {
            if let Some(grp_val) = proxies_map.get(&group.mihomo_name) {
                let now = grp_val
                    .get("now")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let now_disp = now.as_deref().map(|m| {
                    if m == "REJECT" {
                        "REJECT (空组占位)".to_string()
                    } else {
                        display_name_by_mihomo
                            .get(m)
                            .cloned()
                            .unwrap_or_else(|| m.to_string())
                    }
                });
                let now_delay = now
                    .as_deref()
                    .and_then(|m| proxies_map.get(m))
                    .and_then(|v| extract_last_delay(v).1);
                let alive_count = grp_val
                    .get("all")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .filter(|&name| name != "REJECT")
                            .filter(|&name| {
                                proxies_map
                                    .get(name)
                                    .map(|pv| extract_last_delay(pv).0)
                                    .unwrap_or(false)
                            })
                            .count()
                    });
                (true, now, now_disp, now_delay, alive_count)
            } else {
                (true, None, None, None, None)
            }
        } else {
            (false, None, None, None, None)
        };

    ProxyGroupDto {
        id: group.id.clone(),
        name: group.name.clone(),
        mihomo_name: group.mihomo_name.clone(),
        group_type: group.group_type.clone(),
        enabled: group.enabled,
        description: group.description.clone(),
        filter: group.parsed_filter(),
        include_node_ids: group.parsed_include_node_ids(),
        exclude_node_ids: group.parsed_exclude_node_ids(),
        priority_node_ids: group.parsed_priority_node_ids(),
        test_url: effective_test_url(group.test_url.as_deref(), settings),
        expected_status: group.expected_status.clone(),
        interval_secs: group.interval_secs,
        timeout_ms: group.timeout_ms,
        tolerance_ms: group.tolerance_ms,
        lazy: group.lazy,
        max_failed_times: group.max_failed_times,
        lb_strategy: group.lb_strategy.clone(),
        port,
        listen_ip: settings.listen_ip.clone(),
        lan_ip: settings.lan_ip.clone(),
        local_http_proxy: local_http,
        local_socks5_proxy: local_socks5,
        lan_http_proxy: lan_http,
        lan_socks5_proxy: lan_socks5,
        auth_enabled: settings.proxy_auth_enabled,
        member_count,
        is_empty: member_count == 0,
        mihomo_available,
        runtime_now,
        runtime_now_display_name,
        runtime_now_delay_ms,
        runtime_alive_count,
        created_at: group.created_at.clone(),
        updated_at: group.updated_at.clone(),
    }
}

fn build_member_dtos(
    member_node_ids: &[String],
    runnable_health_by_id: &HashMap<String, RunnableProxyRow>,
) -> Vec<GroupMemberDto> {
    member_node_ids
        .iter()
        .filter_map(|nid| runnable_health_by_id.get(nid))
        .map(|row| {
            let (region_code, region_name, region_source) = resolve_node_region(
                &row.node_display_name,
                row.egress_country_code.as_deref(),
                row.egress_region.as_deref(),
            );
            GroupMemberDto {
                node_id: row.node_id.clone(),
                mihomo_name: row.node_mihomo_name.clone(),
                display_name: row.node_display_name.clone(),
                subscription_id: row.subscription_id.clone(),
                subscription_name: row.subscription_name.clone(),
                subscription_short_code: row.subscription_short_code.clone(),
                protocol: row.protocol.clone(),
                local_port: row.port,
                region_code,
                region_name,
                region_source,
                latest_latency_ms: row.latest_latency_ms,
                latest_proxy_status: row.latest_proxy_status.clone(),
                udp_configured: row.udp_configured,
                udp_ok: row.udp_ok,
            }
        })
        .collect()
}

pub async fn list_groups(
    _user: AuthUser,
    State(state): State<AppState>,
) -> AppResult<Json<ApiResponse<Vec<ProxyGroupDto>>>> {
    let settings = state.db.get_settings()?;
    let groups = state.db.list_proxy_groups(false)?;
    let group_ports = state.db.get_all_group_ports()?;
    let runnable = state.db.get_runnable_nodes_with_ports()?;
    let region_hints = state.db.get_node_region_hints()?;

    let display_name_by_mihomo: HashMap<String, String> = runnable
        .iter()
        .map(|(n, _)| (n.mihomo_name.clone(), n.display_name.clone()))
        .collect();

    let mihomo_proxies = state.mihomo.client().get_all_proxies().await.ok();

    let mut items = Vec::with_capacity(groups.len());
    for g in &groups {
        let resolved = resolve_group_members(
            &g.group_type,
            &g.parsed_filter(),
            &g.parsed_include_node_ids(),
            &g.parsed_exclude_node_ids(),
            &g.parsed_priority_node_ids(),
            &runnable,
            &region_hints,
        );
        let port = group_ports.get(&g.id).copied();
        items.push(build_group_dto(
            g,
            port,
            resolved.member_node_ids.len(),
            &settings,
            mihomo_proxies.as_ref(),
            &display_name_by_mihomo,
        ));
    }

    Ok(ApiResponse::ok(items))
}

pub async fn get_group(
    _user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<GroupDetailDto>>> {
    let group = state
        .db
        .get_proxy_group(&id)?
        .ok_or_else(|| AppError::not_found("GROUP_NOT_FOUND", "分组不存在或已删除"))?;
    let settings = state.db.get_settings()?;
    let port = state.db.get_port_for_group(&id)?.map(|p| p.port);
    let runnable = state.db.get_runnable_nodes_with_ports()?;
    let region_hints = state.db.get_node_region_hints()?;
    let runnable_health = state.db.query_runnable_proxies_with_health()?;
    let health_by_id: HashMap<String, RunnableProxyRow> = runnable_health
        .into_iter()
        .map(|r| (r.node_id.clone(), r))
        .collect();
    let display_name_by_mihomo: HashMap<String, String> = runnable
        .iter()
        .map(|(n, _)| (n.mihomo_name.clone(), n.display_name.clone()))
        .collect();

    let resolved = resolve_group_members(
        &group.group_type,
        &group.parsed_filter(),
        &group.parsed_include_node_ids(),
        &group.parsed_exclude_node_ids(),
        &group.parsed_priority_node_ids(),
        &runnable,
        &region_hints,
    );
    let members = build_member_dtos(&resolved.member_node_ids, &health_by_id);
    let mihomo_proxies = state.mihomo.client().get_all_proxies().await.ok();
    let dto = build_group_dto(
        &group,
        port,
        members.len(),
        &settings,
        mihomo_proxies.as_ref(),
        &display_name_by_mihomo,
    );

    Ok(ApiResponse::ok(GroupDetailDto {
        group: dto,
        members,
        warnings: resolved.warnings,
    }))
}

pub async fn preview_group(
    _user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<PreviewGroupReq>,
) -> AppResult<Json<ApiResponse<PreviewGroupResp>>> {
    let filter = normalize_filter(req.filter);
    if let Some(re_str) = filter.name_regex.as_deref().filter(|s| !s.is_empty()) {
        if re_str.len() > 256 {
            return Err(AppError::bad_request(
                "GROUP_INVALID_PARAM",
                "名称正则表达式长度不能超过 256 字符",
            ));
        }
        regex::Regex::new(re_str).map_err(|e| {
            AppError::bad_request(
                "GROUP_INVALID_PARAM",
                format!("名称正则表达式语法无效: {}", e),
            )
        })?;
    }

    let runnable = state.db.get_runnable_nodes_with_ports()?;
    let region_hints = state.db.get_node_region_hints()?;
    let runnable_health = state.db.query_runnable_proxies_with_health()?;
    let health_by_id: HashMap<String, RunnableProxyRow> = runnable_health
        .into_iter()
        .map(|r| (r.node_id.clone(), r))
        .collect();

    let resolved = resolve_group_members(
        &req.group_type,
        &filter,
        &req.include_node_ids,
        &req.exclude_node_ids,
        &req.priority_node_ids,
        &runnable,
        &region_hints,
    );
    let members = build_member_dtos(&resolved.member_node_ids, &health_by_id);
    let count = members.len();

    Ok(ApiResponse::ok(PreviewGroupResp {
        member_count: count,
        is_empty: count == 0,
        members,
        warnings: resolved.warnings,
    }))
}

pub async fn create_group(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateGroupReq>,
) -> AppResult<Json<ApiResponse<Value>>> {
    let filter = normalize_filter(req.filter);
    let name = req.name.trim().to_string();
    let lb_strategy = if req.group_type == "load-balance" {
        Some(
            req.lb_strategy
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("consistent-hashing")
                .to_string(),
        )
    } else {
        None
    };

    validate_group_params(
        &name,
        &req.group_type,
        &filter,
        &req.include_node_ids,
        req.test_url.as_deref(),
        req.expected_status.as_deref(),
        req.interval_secs,
        req.timeout_ms,
        req.tolerance_ms,
        req.max_failed_times,
        lb_strategy.as_deref(),
        req.port,
    )?;

    // Serialize group mutations across read -> port plan -> stage -> publish -> DB commit
    // to prevent TOCTOU races on port allocation and Mihomo staged configs.
    let _mutation_guard = state.group_mutation_lock.lock().await;

    let settings = state.db.get_settings()?;
    if state.db.get_proxy_group_by_name(&name)?.is_some() {
        return Err(AppError::conflict(
            "GROUP_NAME_EXISTS",
            format!("分组名称「{}」已存在", name),
        ));
    }

    let owned = state.mihomo.active_ports_snapshot();
    let planned_port =
        PortAllocator::plan_group_port(&state.db, &settings, None, req.port, &owned)?;

    let now = Utc::now().to_rfc3339();
    let id = Uuid::new_v4().to_string();
    let mihomo_name = make_group_mihomo_name(&id);
    let test_url = req
        .test_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let expected_status = req
        .expected_status
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut new_row = ProxyGroupRow {
        id: id.clone(),
        name: name.clone(),
        mihomo_name: mihomo_name.clone(),
        group_type: req.group_type.clone(),
        enabled: req.enabled,
        description: req
            .description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        filter_json: serde_json::to_string(&filter).unwrap_or_else(|_| "{}".to_string()),
        include_node_ids: serde_json::to_string(&req.include_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        exclude_node_ids: serde_json::to_string(&req.exclude_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        priority_node_ids: serde_json::to_string(&req.priority_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        test_url,
        expected_status,
        interval_secs: req.interval_secs,
        timeout_ms: req.timeout_ms,
        tolerance_ms: req.tolerance_ms,
        lazy: req.lazy,
        max_failed_times: req.max_failed_times,
        lb_strategy,
        last_member_count: 0,
        created_at: now.clone(),
        updated_at: now.clone(),
        deleted_at: None,
    };

    // Stage candidate groups + ports and publish BEFORE committing DB
    let mut staged_groups = state.db.list_enabled_proxy_groups()?;
    if new_row.enabled {
        staged_groups.push(new_row.clone());
    }
    let mut staged_ports = state.db.get_all_group_ports()?;
    staged_ports.insert(id.clone(), planned_port);

    let mut runnable = state.db.get_runnable_nodes_with_ports()?;
    let disabled_member_count = if !new_row.enabled {
        let region_hints = state.db.get_node_region_hints()?;
        resolve_group_members(
            &new_row.group_type,
            &filter,
            &req.include_node_ids,
            &req.exclude_node_ids,
            &req.priority_node_ids,
            &runnable,
            &region_hints,
        )
        .member_node_ids
        .len() as i64
    } else {
        0
    };

    let (pu, pp) = state.auth.proxy_credentials();
    let outcome = state
        .mihomo
        .publish_candidate_with_groups_and_commit(
            &state.db,
            &mut runnable,
            &settings,
            &state.auth.mihomo_secret(),
            &pu,
            &pp,
            false,
            Some(&staged_groups),
            Some(&staged_ports),
            true,
            |outcome| {
                let member_count = if new_row.enabled {
                    outcome
                        .group_member_counts
                        .get(&id)
                        .copied()
                        .unwrap_or(0)
                } else {
                    disabled_member_count
                };
                new_row.last_member_count = member_count;

                // Commit group + port in one transaction while still holding publish_lock
                state.db.with_conn(|conn| {
                    let tx = conn.transaction()?;
                    Database::insert_proxy_group_in_tx(&tx, &new_row)?;
                    PortAllocator::commit_group_port_in_tx(&tx, &id, None, planned_port, &now)?;
                    tx.commit()?;
                    Ok(())
                })?;
                Ok(())
            },
        )
        .await?;
    let member_count = new_row.last_member_count;
    drop(_mutation_guard);

    state.db.record_audit(
        &user.username,
        "group.create",
        "proxy_group",
        Some(&id),
        "success",
        &format!(
            "创建分组「{}」(type={}, port={}, members={})",
            name, new_row.group_type, planned_port, member_count
        ),
    );

    let display_name_by_mihomo: HashMap<String, String> = runnable
        .iter()
        .map(|(n, _)| (n.mihomo_name.clone(), n.display_name.clone()))
        .collect();
    let mihomo_proxies = state.mihomo.client().get_all_proxies().await.ok();
    let dto = build_group_dto(
        &new_row,
        Some(planned_port),
        member_count as usize,
        &settings,
        mihomo_proxies.as_ref(),
        &display_name_by_mihomo,
    );

    Ok(ApiResponse::ok(json!({
        "group": dto,
        "config_revision": outcome.revision.revision,
    })))
}

pub async fn update_group(
    user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<UpdateGroupReq>,
) -> AppResult<Json<ApiResponse<Value>>> {
    let _mutation_guard = state.group_mutation_lock.lock().await;

    let existing = state
        .db
        .get_proxy_group(&id)?
        .ok_or_else(|| AppError::not_found("GROUP_NOT_FOUND", "分组不存在或已删除"))?;
    let settings = state.db.get_settings()?;
    let old_port = state.db.get_port_for_group(&id)?.map(|p| p.port);

    let name = req
        .name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&existing.name)
        .to_string();
    let group_type = req
        .group_type
        .clone()
        .unwrap_or_else(|| existing.group_type.clone());
    let enabled = req.enabled.unwrap_or(existing.enabled);
    let description = match req.description {
        Some(d) => {
            let t = d.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        None => existing.description.clone(),
    };
    let filter = match req.filter {
        Some(f) => normalize_filter(f),
        None => existing.parsed_filter(),
    };
    let include_node_ids = req
        .include_node_ids
        .unwrap_or_else(|| existing.parsed_include_node_ids());
    let exclude_node_ids = req
        .exclude_node_ids
        .unwrap_or_else(|| existing.parsed_exclude_node_ids());
    let priority_node_ids = req
        .priority_node_ids
        .unwrap_or_else(|| existing.parsed_priority_node_ids());
    let test_url = match req.test_url {
        Some(u) => {
            let t = u.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        None => existing.test_url.clone(),
    };
    let expected_status = match req.expected_status {
        Some(s) => {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        None => existing.expected_status.clone(),
    };
    let interval_secs = req.interval_secs.unwrap_or(existing.interval_secs);
    let timeout_ms = req.timeout_ms.unwrap_or(existing.timeout_ms);
    let tolerance_ms = req.tolerance_ms.unwrap_or(existing.tolerance_ms);
    let lazy = req.lazy.unwrap_or(existing.lazy);
    let max_failed_times = req.max_failed_times.unwrap_or(existing.max_failed_times);
    let lb_strategy = if group_type == "load-balance" {
        Some(
            req.lb_strategy
                .as_deref()
                .or(existing.lb_strategy.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("consistent-hashing")
                .to_string(),
        )
    } else {
        None
    };

    validate_group_params(
        &name,
        &group_type,
        &filter,
        &include_node_ids,
        test_url.as_deref(),
        expected_status.as_deref(),
        interval_secs,
        timeout_ms,
        tolerance_ms,
        max_failed_times,
        lb_strategy.as_deref(),
        req.port,
    )?;

    if name != existing.name {
        if let Some(dup) = state.db.get_proxy_group_by_name(&name)? {
            if dup.id != id {
                return Err(AppError::conflict(
                    "GROUP_NAME_EXISTS",
                    format!("分组名称「{}」已存在", name),
                ));
            }
        }
    }

    let owned = state.mihomo.active_ports_snapshot();
    let planned_port =
        PortAllocator::plan_group_port(&state.db, &settings, old_port, req.port, &owned)?;

    let now = Utc::now().to_rfc3339();
    let mut updated_row = ProxyGroupRow {
        id: id.clone(),
        name: name.clone(),
        mihomo_name: existing.mihomo_name.clone(),
        group_type,
        enabled,
        description,
        filter_json: serde_json::to_string(&filter).unwrap_or_else(|_| "{}".to_string()),
        include_node_ids: serde_json::to_string(&include_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        exclude_node_ids: serde_json::to_string(&exclude_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        priority_node_ids: serde_json::to_string(&priority_node_ids)
            .unwrap_or_else(|_| "[]".to_string()),
        test_url,
        expected_status,
        interval_secs,
        timeout_ms,
        tolerance_ms,
        lazy,
        max_failed_times,
        lb_strategy,
        last_member_count: existing.last_member_count,
        created_at: existing.created_at.clone(),
        updated_at: now.clone(),
        deleted_at: None,
    };

    // Build staged enabled groups list
    let mut staged_groups: Vec<ProxyGroupRow> = state
        .db
        .list_enabled_proxy_groups()?
        .into_iter()
        .filter(|g| g.id != id)
        .collect();
    if updated_row.enabled {
        staged_groups.push(updated_row.clone());
    }
    let mut staged_ports = state.db.get_all_group_ports()?;
    staged_ports.insert(id.clone(), planned_port);

    let mut runnable = state.db.get_runnable_nodes_with_ports()?;
    let disabled_member_count = if !updated_row.enabled {
        let region_hints = state.db.get_node_region_hints()?;
        resolve_group_members(
            &updated_row.group_type,
            &filter,
            &include_node_ids,
            &exclude_node_ids,
            &priority_node_ids,
            &runnable,
            &region_hints,
        )
        .member_node_ids
        .len() as i64
    } else {
        0
    };

    let (pu, pp) = state.auth.proxy_credentials();
    let outcome = state
        .mihomo
        .publish_candidate_with_groups_and_commit(
            &state.db,
            &mut runnable,
            &settings,
            &state.auth.mihomo_secret(),
            &pu,
            &pp,
            false,
            Some(&staged_groups),
            Some(&staged_ports),
            true,
            |outcome| {
                let member_count = if updated_row.enabled {
                    outcome
                        .group_member_counts
                        .get(&id)
                        .copied()
                        .unwrap_or(0)
                } else {
                    disabled_member_count
                };
                updated_row.last_member_count = member_count;

                state.db.with_conn(|conn| {
                    let tx = conn.transaction()?;
                    Database::update_proxy_group_in_tx(&tx, &updated_row)?;
                    PortAllocator::commit_group_port_in_tx(&tx, &id, old_port, planned_port, &now)?;
                    tx.commit()?;
                    Ok(())
                })?;
                Ok(())
            },
        )
        .await?;
    let member_count = updated_row.last_member_count;
    drop(_mutation_guard);

    state.db.record_audit(
        &user.username,
        "group.update",
        "proxy_group",
        Some(&id),
        "success",
        &format!(
            "更新分组「{}」(type={}, enabled={}, port={}, members={})",
            name, updated_row.group_type, updated_row.enabled, planned_port, member_count
        ),
    );

    let display_name_by_mihomo: HashMap<String, String> = runnable
        .iter()
        .map(|(n, _)| (n.mihomo_name.clone(), n.display_name.clone()))
        .collect();
    let mihomo_proxies = state.mihomo.client().get_all_proxies().await.ok();
    let dto = build_group_dto(
        &updated_row,
        Some(planned_port),
        member_count as usize,
        &settings,
        mihomo_proxies.as_ref(),
        &display_name_by_mihomo,
    );

    Ok(ApiResponse::ok(json!({
        "group": dto,
        "config_revision": outcome.revision.revision,
    })))
}

pub async fn delete_group(
    user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<Value>>> {
    let _mutation_guard = state.group_mutation_lock.lock().await;

    let existing = state
        .db
        .get_proxy_group(&id)?
        .ok_or_else(|| AppError::not_found("GROUP_NOT_FOUND", "分组不存在或已删除"))?;
    let settings = state.db.get_settings()?;
    let old_port = state.db.get_port_for_group(&id)?.map(|p| p.port);

    let staged_groups: Vec<ProxyGroupRow> = state
        .db
        .list_enabled_proxy_groups()?
        .into_iter()
        .filter(|g| g.id != id)
        .collect();
    let mut staged_ports = state.db.get_all_group_ports()?;
    staged_ports.remove(&id);

    let mut runnable = state.db.get_runnable_nodes_with_ports()?;
    let (pu, pp) = state.auth.proxy_credentials();
    let now = Utc::now().to_rfc3339();
    let outcome = state
        .mihomo
        .publish_candidate_with_groups_and_commit(
            &state.db,
            &mut runnable,
            &settings,
            &state.auth.mihomo_secret(),
            &pu,
            &pp,
            false,
            Some(&staged_groups),
            Some(&staged_ports),
            true,
            |_outcome| {
                state.db.with_conn(|conn| {
                    let tx = conn.transaction()?;
                    Database::soft_delete_proxy_group_in_tx(&tx, &id, &now)?;
                    PortAllocator::release_group_port_in_tx(&tx, &id, &now)?;
                    tx.commit()?;
                    Ok(())
                })?;
                Ok(())
            },
        )
        .await?;
    drop(_mutation_guard);

    state.db.record_audit(
        &user.username,
        "group.delete",
        "proxy_group",
        Some(&id),
        "success",
        &format!("删除分组「{}」(released_port={:?})", existing.name, old_port),
    );

    Ok(ApiResponse::ok(json!({
        "deleted": true,
        "id": id,
        "released_port": old_port,
        "config_revision": outcome.revision.revision,
    })))
}

pub async fn get_group_runtime(
    _user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<GroupRuntimeDto>>> {
    let group = state
        .db
        .get_proxy_group(&id)?
        .ok_or_else(|| AppError::not_found("GROUP_NOT_FOUND", "分组不存在或已删除"))?;

    let proxies_map = state.mihomo.client().get_all_proxies().await.map_err(|e| {
        AppError::bad_gateway(
            "MIHOMO_CONTROLLER_UNAVAILABLE",
            format!("无法连接 Mihomo Controller 获取分组运行态: {}", e),
            json!({}),
        )
    })?;

    let runnable_health = state.db.query_runnable_proxies_with_health()?;
    let node_by_mihomo: HashMap<String, RunnableProxyRow> = runnable_health
        .into_iter()
        .map(|r| (r.node_mihomo_name.clone(), r))
        .collect();

    let Some(grp_val) = proxies_map.get(&group.mihomo_name) else {
        return Ok(ApiResponse::ok(GroupRuntimeDto {
            group_id: group.id,
            mihomo_name: group.mihomo_name,
            mihomo_available: true,
            now: None,
            now_display_name: None,
            now_delay_ms: None,
            all_failed: false,
            members: Vec::new(),
        }));
    };

    let now = grp_val
        .get("now")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from);
    let now_display_name = now.as_deref().map(|m| {
        if m == "REJECT" {
            "REJECT (空组占位)".to_string()
        } else {
            node_by_mihomo
                .get(m)
                .map(|r| r.node_display_name.clone())
                .unwrap_or_else(|| m.to_string())
        }
    });
    let now_delay_ms = now
        .as_deref()
        .and_then(|m| proxies_map.get(m))
        .and_then(|v| extract_last_delay(v).1);

    let mut members = Vec::new();
    let mut alive_count = 0usize;
    let mut real_member_count = 0usize;
    if let Some(all_arr) = grp_val.get("all").and_then(|v| v.as_array()) {
        for item in all_arr {
            let Some(m_name) = item.as_str() else {
                continue;
            };
            if m_name == "REJECT" {
                continue;
            }
            real_member_count += 1;
            let (alive, last_delay_ms, last_tested_at) = proxies_map
                .get(m_name)
                .map(extract_last_delay)
                .unwrap_or((false, None, None));
            if alive {
                alive_count += 1;
            }
            let info = node_by_mihomo.get(m_name);
            members.push(GroupRuntimeMemberDto {
                node_id: info.map(|r| r.node_id.clone()),
                mihomo_name: m_name.to_string(),
                display_name: info
                    .map(|r| r.node_display_name.clone())
                    .unwrap_or_else(|| m_name.to_string()),
                subscription_name: info.map(|r| r.subscription_name.clone()),
                alive,
                last_delay_ms,
                last_tested_at,
                is_current: now.as_deref() == Some(m_name),
                udp_configured: info.map(|r| r.udp_configured),
                udp_ok: info.and_then(|r| r.udp_ok),
            });
        }
    }

    Ok(ApiResponse::ok(GroupRuntimeDto {
        group_id: group.id,
        mihomo_name: group.mihomo_name,
        mihomo_available: true,
        now,
        now_display_name,
        now_delay_ms,
        all_failed: real_member_count > 0 && alive_count == 0,
        members,
    }))
}

pub async fn delay_test_group(
    user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<DelayTestGroupReq>>,
) -> AppResult<Json<ApiResponse<GroupDelayTestResp>>> {
    let group = state
        .db
        .get_proxy_group(&id)?
        .ok_or_else(|| AppError::not_found("GROUP_NOT_FOUND", "分组不存在或已删除"))?;
    if !group.enabled {
        return Err(AppError::bad_request(
            "GROUP_DISABLED",
            "分组当前已禁用，请先启用后再执行测速",
        ));
    }
    let settings = state.db.get_settings()?;
    let req = body.map(|Json(v)| v).unwrap_or_default();

    let test_url = match req.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(u) => {
            validate_test_url(u, "url")?;
            u.to_string()
        }
        None => effective_test_url(group.test_url.as_deref(), &settings),
    };
    let timeout_ms = req
        .timeout_ms
        .unwrap_or(group.timeout_ms.clamp(500, 30000) as u32);
    if !(500..=30000).contains(&timeout_ms) {
        return Err(AppError::bad_request(
            "GROUP_INVALID_PARAM",
            "测速超时需在 500 到 30000 毫秒之间",
        ));
    }

    let delays = state
        .mihomo
        .client()
        .group_delay(
            &group.mihomo_name,
            &test_url,
            timeout_ms,
            group.expected_status.as_deref(),
        )
        .await
        .map_err(|e| {
            AppError::bad_gateway(
                "MIHOMO_CONTROLLER_UNAVAILABLE",
                format!("Mihomo 分组测速失败: {}", e),
                json!({}),
            )
        })?;

    // Fetch updated group state from Mihomo to get member list and newly selected `now`
    let grp_val = state.mihomo.client().get_proxy(&group.mihomo_name).await.ok();
    let now = grp_val
        .as_ref()
        .and_then(|v| v.get("now"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from);

    let runnable_health = state.db.query_runnable_proxies_with_health()?;
    let node_by_mihomo: HashMap<String, RunnableProxyRow> = runnable_health
        .into_iter()
        .map(|r| (r.node_mihomo_name.clone(), r))
        .collect();

    let now_display_name = now.as_deref().map(|m| {
        node_by_mihomo
            .get(m)
            .map(|r| r.node_display_name.clone())
            .unwrap_or_else(|| m.to_string())
    });

    let all_names: Vec<String> = grp_val
        .as_ref()
        .and_then(|v| v.get("all"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .filter(|&s| s != "REJECT")
                .map(String::from)
                .collect()
        })
        .unwrap_or_else(|| delays.keys().cloned().collect());

    let mut members = Vec::with_capacity(all_names.len());
    let mut alive_count = 0usize;
    for m_name in &all_names {
        let delay = delays.get(m_name).copied().filter(|&d| d > 0);
        let alive = delay.is_some();
        if alive {
            alive_count += 1;
        }
        let info = node_by_mihomo.get(m_name);
        members.push(GroupDelayTestMemberDto {
            node_id: info.map(|r| r.node_id.clone()),
            mihomo_name: m_name.clone(),
            display_name: info
                .map(|r| r.node_display_name.clone())
                .unwrap_or_else(|| m_name.clone()),
            alive,
            delay_ms: delay,
        });
    }
    members.sort_by_key(|m| (m.delay_ms.unwrap_or(u64::MAX), m.display_name.clone()));

    state.db.record_audit(
        &user.username,
        "group.delay_test",
        "proxy_group",
        Some(&group.id),
        "success",
        &format!(
            "手动测速分组「{}」: alive={}/{}, now={:?}",
            group.name,
            alive_count,
            members.len(),
            now_display_name
        ),
    );

    Ok(ApiResponse::ok(GroupDelayTestResp {
        group_id: group.id,
        mihomo_name: group.mihomo_name,
        test_url,
        timeout_ms,
        tested_count: members.len(),
        alive_count,
        now,
        now_display_name,
        members,
    }))
}
