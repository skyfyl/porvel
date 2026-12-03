use crate::api::{AppState, AuthUser};
use crate::error::{ApiResponse, AppError, AppResult};
use crate::models::ReassignPortReq;
use crate::port_allocator::PortAllocator;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct ListPortsQuery {
    pub subscription_id: Option<String>,
    pub status: Option<String>,
    pub udp: Option<String>,
    pub search: Option<String>,
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_page_size")]
    pub page_size: i64,
}

#[derive(Debug, Deserialize)]
pub struct BatchTestPortsReq {
    pub ports: Option<Vec<u16>>,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn default_page() -> i64 {
    1
}

fn default_page_size() -> i64 {
    50
}

pub async fn list_ports(
    State(state): State<AppState>,
    _user: AuthUser,
    Query(q): Query<ListPortsQuery>,
) -> AppResult<Json<ApiResponse<crate::models::PaginatedResponse<crate::models::PortDto>>>> {
    let settings = state.db.get_settings()?;
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 300);
    let res = state.db.query_ports_dto(
        &settings,
        q.subscription_id.as_deref(),
        q.status.as_deref(),
        q.udp.as_deref(),
        q.search.as_deref(),
        page,
        page_size,
    )?;
    Ok(ApiResponse::ok(res))
}

pub async fn get_port(
    State(state): State<AppState>,
    _user: AuthUser,
    Path(port): Path<u16>,
) -> AppResult<Json<ApiResponse<crate::models::PortDto>>> {
    let settings = state.db.get_settings()?;
    let dto = state
        .db
        .get_port_dto(&settings, port)?
        .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "端口映射不存在"))?;
    Ok(ApiResponse::ok(dto))
}

pub async fn test_port(
    State(state): State<AppState>,
    user: AuthUser,
    Path(port): Path<u16>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let alloc = state
        .db
        .get_port_allocation(port)?
        .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "端口映射不存在"))?;
    let settings = state.db.get_settings()?;

    if let Some(node_id) = alloc.node_id {
        let hc = state
            .health_checker
            .check_node(&node_id, true)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        state.db.record_audit(
            &user.username,
            "PORT_TEST",
            "port",
            Some(&port.to_string()),
            "success",
            &format!(
                "端口 {} 测试: listener={}, http={}, socks5={}, egress_ip={:?}",
                port, hc.listener_status, hc.http_ok, hc.socks5_ok, hc.egress_ip
            ),
        );
        return Ok(ApiResponse::ok(json!({
            "port": port,
            "node_id": node_id,
            "listener_up": hc.listener_status == "listener_up",
            "proxy_connectivity_ok": hc.proxy_status == "proxy_connectivity_ok",
            "http_ok": hc.http_ok,
            "socks5_ok": hc.socks5_ok,
            "udp_ok": hc.udp_ok,
            "latency_ms": hc.latency_ms,
            "egress_ip": hc.egress_ip,
            "egress_country_code": hc.egress_country_code,
            "egress_region": hc.egress_region,
            "test_target": hc.test_target,
            "error_code": hc.error_code,
            "error_message": hc.error_message_redacted
        })));
    }

    if let Some(group_id) = alloc.group_id {
        let group = state.db.get_proxy_group(&group_id)?;
        let target_url = group
            .as_ref()
            .map(|g| crate::proxy_groups::effective_test_url(g.test_url.as_deref(), &settings));
        let probe = state
            .health_checker
            .check_port_direct(port, target_url.as_deref(), true)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        state.db.record_audit(
            &user.username,
            "PORT_TEST",
            "port",
            Some(&port.to_string()),
            "success",
            &format!(
                "分组端口 {} 测试 (group_id={}): listener={}, http={}, socks5={}, egress_ip={:?}",
                port,
                group_id,
                if probe.listener_up { "listener_up" } else { "listener_down" },
                probe.http_ok,
                probe.socks5_ok,
                probe.egress_ip
            ),
        );
        return Ok(ApiResponse::ok(json!({
            "port": port,
            "node_id": null,
            "group_id": group_id,
            "group_name": group.as_ref().map(|g| g.name.as_str()),
            "listener_up": probe.listener_up,
            "proxy_connectivity_ok": probe.proxy_connectivity_ok,
            "http_ok": probe.http_ok,
            "socks5_ok": probe.socks5_ok,
            "udp_ok": probe.udp_ok,
            "latency_ms": probe.latency_ms,
            "egress_ip": probe.egress_ip,
            "egress_country_code": probe.egress_country_code,
            "egress_region": probe.egress_region,
            "test_target": probe.test_target,
            "error_code": probe.error_code,
            "error_message": probe.error_message_redacted
        })));
    }

    let up = state
        .health_checker
        .check_listener_only(&settings.listen_ip, port)
        .await;
    Ok(ApiResponse::ok(json!({
        "port": port,
        "node_id": null,
        "listener_up": up,
        "proxy_connectivity_ok": false
    })))
}

pub async fn batch_test_ports(
    State(state): State<AppState>,
    user: AuthUser,
    body: Option<Json<BatchTestPortsReq>>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let settings = state.db.get_settings()?;
    let req = body.map(|b| b.0).unwrap_or(BatchTestPortsReq {
        ports: None,
        limit: Some(500),
    });

    let target_ports: Vec<u16> = if let Some(list) = req.ports {
        list
    } else {
        let runnable = state.db.get_runnable_nodes_with_ports()?;
        let enabled_groups = state.db.list_enabled_proxy_groups()?;
        let group_ports = state.db.get_all_group_ports()?;
        let lim = req.limit.unwrap_or(500).min(1000);
        let mut ports: Vec<u16> = runnable.into_iter().map(|(_, p)| p).collect();
        for g in enabled_groups {
            if let Some(&gp) = group_ports.get(&g.id) {
                ports.push(gp);
            }
        }
        ports.truncate(lim);
        ports
    };

    let mut handles = Vec::with_capacity(target_ports.len());
    for port in target_ports {
        let hc = state.health_checker.clone();
        let listen_ip = settings.listen_ip.clone();
        handles.push(tokio::spawn(async move {
            let up = hc.check_listener_only(&listen_ip, port).await;
            (port, up)
        }));
    }

    let mut results = Vec::new();
    let mut up_count = 0usize;
    let mut down_count = 0usize;
    for h in handles {
        if let Ok((port, up)) = h.await {
            if up {
                up_count += 1;
            } else {
                down_count += 1;
            }
            results.push(json!({ "port": port, "listener_up": up }));
        }
    }
    results.sort_by_key(|v| v["port"].as_u64().unwrap_or(0));

    state.db.record_audit(
        &user.username,
        "PORT_BATCH_TEST",
        "port",
        None,
        "success",
        &format!("批量监听测试完成: up={}, down={}", up_count, down_count),
    );

    Ok(ApiResponse::ok(json!({
        "total": up_count + down_count,
        "up_count": up_count,
        "down_count": down_count,
        "results": results
    })))
}

pub async fn reassign_port(
    State(state): State<AppState>,
    user: AuthUser,
    Path(port): Path<u16>,
    Json(req): Json<ReassignPortReq>,
) -> AppResult<Json<ApiResponse<crate::models::PortDto>>> {
    if !req.confirm {
        return Err(AppError::bad_request(
            "CONFIRMATION_REQUIRED",
            "重新分配端口必须显式确认 (confirm=true)",
        ));
    }
    let settings = state.db.get_settings()?;
    let owned = state.mihomo.active_ports_snapshot();

    // Two-phase: validate reassignment -> publish candidate to Mihomo FIRST -> commit DB only on success
    let node_id =
        PortAllocator::validate_reassign_port(&state.db, &settings, port, req.new_port, &owned)?;

    let mut runnable = state.db.get_runnable_nodes_with_ports()?;
    let mut affected_live = false;
    for (n, p) in &mut runnable {
        if n.id == node_id && *p == port {
            *p = req.new_port;
            affected_live = true;
        }
    }
    if affected_live {
        runnable.sort_by_key(|(_, p)| *p);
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

    let updated_owned = state.mihomo.active_ports_snapshot();
    let _ = PortAllocator::reassign_port(&state.db, &settings, port, req.new_port, &updated_owned)?;

    state.db.record_audit(
        &user.username,
        "PORT_REASSIGN",
        "port",
        Some(&req.new_port.to_string()),
        "success",
        &format!("管理员将节点 {} 端口从 {} 重分配为 {}", node_id, port, req.new_port),
    );

    let dto = state
        .db
        .get_port_dto(&settings, req.new_port)?
        .ok_or_else(|| AppError::internal("端口更新后查询失败"))?;
    Ok(ApiResponse::ok(dto))
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
}

/// Explicit user-initiated action to reveal proxy authentication credentials and copyable URI snippets.
/// Regular GET /ports never exposes plaintext passwords.
pub async fn reveal_port_credentials(
    State(state): State<AppState>,
    user: AuthUser,
    Path(port): Path<u16>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let settings = state.db.get_settings()?;
    let _alloc = state
        .db
        .get_port_allocation(port)?
        .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "端口不存在"))?;

    let (pu, pp) = state.auth.proxy_credentials();
    let auth_enabled = settings.proxy_auth_enabled;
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
    let local_hp = format_host_port(local_host, port);
    let lan_hp = format_host_port(lan_host, port);
    state.db.record_audit(
        &user.username,
        "PORT_REVEAL_CREDENTIALS",
        "port",
        Some(&port.to_string()),
        "success",
        &format!(
            "管理员主动查看端口 {} 的代理连接信息 (auth_enabled={})",
            port, auth_enabled
        ),
    );

    if auth_enabled {
        Ok(ApiResponse::ok(json!({
            "port": port,
            "listen_ip": settings.listen_ip,
            "auth_enabled": true,
            "username": pu,
            "password": pp,
            "local_http_url": format!("http://{}:{}@{}", pu, pp, local_hp),
            "local_socks5_url": format!("socks5://{}:{}@{}", pu, pp, local_hp),
            "lan_http_url": format!("http://{}:{}@{}", pu, pp, lan_hp),
            "lan_socks5_url": format!("socks5://{}:{}@{}", pu, pp, lan_hp),
            "curl_http_example": format!("curl -x http://{}:{}@{} https://api.ipify.org", pu, pp, local_hp),
            "curl_socks5_example": format!("curl --socks5-hostname {}:{}@{} https://api.ipify.org", pu, pp, local_hp)
        })))
    } else {
        Ok(ApiResponse::ok(json!({
            "port": port,
            "listen_ip": settings.listen_ip,
            "auth_enabled": false,
            "username": "",
            "password": "",
            "local_http_url": format!("http://{}", local_hp),
            "local_socks5_url": format!("socks5://{}", local_hp),
            "lan_http_url": format!("http://{}", lan_hp),
            "lan_socks5_url": format!("socks5://{}", lan_hp),
            "curl_http_example": format!("curl -x http://{} https://api.ipify.org", local_hp),
            "curl_socks5_example": format!("curl --socks5-hostname {} https://api.ipify.org", local_hp)
        })))
    }
}
