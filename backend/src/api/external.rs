use crate::api::AppState;
use crate::error::{ApiErrorBody, ApiResponse, AppError, AppResult, ResponseMeta};
use crate::proxy_pool::{
    build_ext_proxy_dto, resolve_host_for_caller, resolve_region_code, ExtAirportDto,
    ExtFailureReportReq, ExtFailureReportResp, ExtPickResponse, ExtProxyDto, ExtProxyHealthDto,
    ExtProxyListResponse, ExtStatsDto, ExtSuccessReportResp, ProxyFilter,
};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use tower_http::cors::{Any, CorsLayer};
use utoipa::{IntoParams, OpenApi, ToSchema};

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtHealthzResp {
    pub status: String,
    pub external_api_enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeProxyList {
    pub data: ExtProxyListResponse,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopePick {
    pub data: ExtPickResponse,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeProxy {
    pub data: ExtProxyDto,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeFailureReport {
    pub data: ExtFailureReportResp,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeSuccessReport {
    pub data: ExtSuccessReportResp,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeAirports {
    pub data: Vec<ExtAirportDto>,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeStats {
    pub data: ExtStatsDto,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtGroupDto {
    pub id: String,
    pub name: String,
    pub group_type: String,
    pub port: u16,
    pub host: String,
    pub http_proxy: String,
    pub socks5_proxy: String,
    pub auth_enabled: bool,
    pub username: Option<String>,
    pub password: Option<String>,
    pub member_count: usize,
    pub is_empty: bool,
    pub active: bool,
    pub now: Option<String>,
    pub now_display_name: Option<String>,
    pub test_url: String,
    pub interval_secs: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtGroupListResponse {
    pub items: Vec<ExtGroupDto>,
    pub total: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtEnvelopeGroupList {
    pub data: ExtGroupListResponse,
    pub meta: ExtMetaDoc,
    pub error: Option<ExtErrorDoc>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ExtListGroupsQuery {
    /// Host resolution mode: auto (default), lan, or local
    #[serde(default = "default_auto")]
    pub host_mode: String,
    /// Optional filter by group type: url-test, fallback, load-balance
    pub group_type: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtMetaDoc {
    pub request_id: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExtErrorDoc {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ExtListProxiesQuery {
    /// Filter by airport short code (e.g. A01,A02), subscription ID, or airport name (comma-separated)
    pub airport: Option<String>,
    /// Filter by protocol (e.g. vless,hysteria2,vmess,anytls; comma-separated)
    pub protocol: Option<String>,
    /// Filter by region code or Chinese name (e.g. HK,US,JP,SG or 香港,美国; comma-separated)
    pub region: Option<String>,
    /// Substring match against node display name
    pub keyword: Option<String>,
    /// Exclude nodes whose display name contains any of these comma-separated terms
    pub exclude_keyword: Option<String>,
    /// Exclude common airport notice/info pseudo-nodes (default true)
    #[serde(default = "default_true")]
    pub exclude_notice: bool,
    /// Return only nodes whose latest health check passed dual-protocol connectivity
    #[serde(default)]
    pub healthy_only: bool,
    /// Return only nodes verified to support SOCKS5 UDP relay (`udp_ok=true`)
    #[serde(default)]
    pub udp_only: bool,
    /// Include ports currently in failure cooldown (default false)
    #[serde(default)]
    pub include_cooldown: bool,
    /// Upper bound on latest measured latency in milliseconds
    pub max_latency_ms: Option<i64>,
    /// Comma-separated port numbers to exclude (e.g. 20001,20005)
    pub exclude_ports: Option<String>,
    /// Host resolution mode: auto (default), lan, or local
    #[serde(default = "default_auto")]
    pub host_mode: String,
    /// Sort order: latency_asc (default), port_asc, port_desc, airport_asc
    #[serde(default = "default_sort")]
    pub sort: String,
    #[serde(default = "default_page")]
    pub page: usize,
    #[serde(default = "default_page_size")]
    pub page_size: usize,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ExtPickQuery {
    /// Selection strategy: lowest_latency (default), round_robin, random, sticky
    #[serde(default = "default_strategy")]
    pub strategy: String,
    /// Number of unique proxies to pick (1..=20, default 1)
    #[serde(default = "default_count")]
    pub count: usize,
    /// Required when strategy=sticky; hashes stably to the same proxy while healthy
    pub session_key: Option<String>,
    /// Filter by airport short code, ID, or name (comma-separated)
    pub airport: Option<String>,
    /// Filter by protocol (comma-separated)
    pub protocol: Option<String>,
    /// Filter by region code or Chinese name (comma-separated)
    pub region: Option<String>,
    /// Substring match against node display name
    pub keyword: Option<String>,
    /// Exclude nodes containing any of these comma-separated keywords
    pub exclude_keyword: Option<String>,
    /// Exclude common notice pseudo-nodes (default true)
    #[serde(default = "default_true")]
    pub exclude_notice: bool,
    /// Prefer nodes with proxy_connectivity_ok (default true)
    #[serde(default = "default_true")]
    pub healthy_only: bool,
    /// Restrict to nodes verified to support SOCKS5 UDP relay (`udp_ok=true`)
    #[serde(default)]
    pub udp_only: bool,
    /// Fallback to unchecked (non-failed) nodes when no health checks exist yet (default true)
    #[serde(default = "default_true")]
    pub fallback_unchecked: bool,
    /// Upper bound on latest latency in milliseconds
    pub max_latency_ms: Option<i64>,
    /// Comma-separated port numbers to exclude from picking
    pub exclude_ports: Option<String>,
    /// Host resolution mode: auto (default), lan, or local
    #[serde(default = "default_auto")]
    pub host_mode: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ExtPickBody {
    /// Selection strategy: lowest_latency (default), round_robin, random, sticky
    #[serde(default = "default_strategy")]
    pub strategy: String,
    /// Number of unique proxies to pick (1..=20, default 1)
    #[serde(default = "default_count")]
    pub count: usize,
    /// Required when strategy=sticky
    pub session_key: Option<String>,
    /// Airports to filter (short codes like A01, subscription IDs, or names)
    #[serde(default)]
    pub airports: Vec<String>,
    /// Protocols to filter (e.g. vless, hysteria2)
    #[serde(default)]
    pub protocols: Vec<String>,
    /// Regions to filter (e.g. HK, US, 日本)
    #[serde(default)]
    pub regions: Vec<String>,
    pub keyword: Option<String>,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    #[serde(default = "default_true")]
    pub exclude_notice: bool,
    #[serde(default = "default_true")]
    pub healthy_only: bool,
    #[serde(default)]
    pub udp_only: bool,
    #[serde(default = "default_true")]
    pub fallback_unchecked: bool,
    pub max_latency_ms: Option<i64>,
    #[serde(default)]
    pub exclude_ports: Vec<u16>,
    #[serde(default = "default_auto")]
    pub host_mode: String,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ExtPortQuery {
    /// Host resolution mode: auto (default), lan, or local
    #[serde(default = "default_auto")]
    pub host_mode: String,
}

fn default_true() -> bool {
    true
}
fn default_auto() -> String {
    "auto".to_string()
}
fn default_sort() -> String {
    "latency_asc".to_string()
}
fn default_strategy() -> String {
    "lowest_latency".to_string()
}
fn default_count() -> usize {
    1
}
fn default_page() -> usize {
    1
}
fn default_page_size() -> usize {
    50
}

fn split_csv(opt: &Option<String>) -> Vec<String> {
    opt.as_deref()
        .map(|s| {
            s.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_ports_csv(opt: &Option<String>) -> HashSet<u16> {
    split_csv(opt)
        .into_iter()
        .filter_map(|s| s.parse::<u16>().ok())
        .collect()
}

fn extract_peer_ip(req: &Request) -> Option<IpAddr> {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip())
}

async fn ip_whitelist_only_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(peer_ip) = extract_peer_ip(&req) else {
        return AppError::forbidden("IP_NOT_ALLOWED", "无法确认来源 IP，拒绝访问").into_response();
    };
    if let Err(err) = state.proxy_pool.check_ip_allowed(peer_ip) {
        return err.into_response();
    }
    next.run(req).await
}

async fn ext_access_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(peer_ip) = extract_peer_ip(&req) else {
        return AppError::forbidden("IP_NOT_ALLOWED", "无法确认来源 IP，拒绝访问").into_response();
    };
    if let Err(err) = state.proxy_pool.check_access(peer_ip) {
        return err.into_response();
    }
    next.run(req).await
}

#[utoipa::path(
    get,
    path = "/ext/v1/proxies",
    tag = "Proxies",
    summary = "查询可用本地/局域网代理列表",
    params(ExtListProxiesQuery),
    responses(
        (status = 200, description = "可用代理分页列表", body = ExtEnvelopeProxyList),
        (status = 403, description = "IP 不在白名单或外部 API 已关闭")
    )
)]
pub async fn list_proxies(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<ExtListProxiesQuery>,
) -> AppResult<Json<ApiResponse<ExtProxyListResponse>>> {
    let settings = state.db.get_settings()?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let (pu, pp) = state.auth.proxy_credentials();

    let filter = ProxyFilter {
        airports: split_csv(&q.airport),
        protocols: split_csv(&q.protocol),
        regions: split_csv(&q.region),
        keyword: q.keyword,
        exclude_keywords: split_csv(&q.exclude_keyword),
        exclude_notice: q.exclude_notice,
        healthy_only: q.healthy_only,
        udp_only: q.udp_only,
        include_cooldown: q.include_cooldown,
        max_latency_ms: q.max_latency_ms,
        exclude_ports: parse_ports_csv(&q.exclude_ports),
        host_mode: q.host_mode,
    };

    let (mut items, _, _) = state.proxy_pool.build_filtered_proxies(
        &rows,
        &active_ports,
        &settings,
        (&pu, &pp),
        addr.ip(),
        &filter,
    );

    match q.sort.as_str() {
        "port_asc" => items.sort_by_key(|p| p.port),
        "port_desc" => items.sort_by(|a, b| b.port.cmp(&a.port)),
        "airport_asc" => items.sort_by(|a, b| {
            a.airport_code
                .cmp(&b.airport_code)
                .then_with(|| a.port.cmp(&b.port))
        }),
        _ => items.sort_by_key(|p| (p.health.latency_ms.unwrap_or(i64::MAX), p.port)),
    }

    let total = items.len();
    let page = q.page.max(1);
    let page_size = q.page_size.clamp(1, 300);
    let offset = (page - 1) * page_size;
    let paged: Vec<ExtProxyDto> = items.into_iter().skip(offset).take(page_size).collect();

    Ok(ApiResponse::ok(ExtProxyListResponse {
        items: paged,
        total,
        page,
        page_size,
    }))
}

#[utoipa::path(
    get,
    path = "/ext/v1/proxies/pick",
    tag = "Proxy Pool",
    summary = "按策略智能挑选代理（GET 快捷版）",
    params(ExtPickQuery),
    responses(
        (status = 200, description = "挑选成功", body = ExtEnvelopePick),
        (status = 400, description = "参数非法"),
        (status = 403, description = "IP 不在白名单或外部 API 已关闭"),
        (status = 503, description = "当前条件下无可用代理")
    )
)]
pub async fn pick_proxies_get(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<ExtPickQuery>,
) -> AppResult<Json<ApiResponse<ExtPickResponse>>> {
    let settings = state.db.get_settings()?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let (pu, pp) = state.auth.proxy_credentials();

    let filter = ProxyFilter {
        airports: split_csv(&q.airport),
        protocols: split_csv(&q.protocol),
        regions: split_csv(&q.region),
        keyword: q.keyword,
        exclude_keywords: split_csv(&q.exclude_keyword),
        exclude_notice: q.exclude_notice,
        healthy_only: q.healthy_only,
        udp_only: q.udp_only,
        include_cooldown: false,
        max_latency_ms: q.max_latency_ms,
        exclude_ports: parse_ports_csv(&q.exclude_ports),
        host_mode: q.host_mode,
    };

    let res = state.proxy_pool.pick_proxies(
        &rows,
        &active_ports,
        &settings,
        (&pu, &pp),
        addr.ip(),
        &filter,
        &q.strategy,
        q.count,
        q.fallback_unchecked,
        q.session_key.as_deref(),
    )?;
    Ok(ApiResponse::ok(res))
}

#[utoipa::path(
    post,
    path = "/ext/v1/proxies/pick",
    tag = "Proxy Pool",
    summary = "按策略智能挑选代理（POST 复杂条件版）",
    request_body = ExtPickBody,
    responses(
        (status = 200, description = "挑选成功", body = ExtEnvelopePick),
        (status = 400, description = "参数非法"),
        (status = 403, description = "IP 不在白名单或外部 API 已关闭"),
        (status = 503, description = "当前条件下无可用代理")
    )
)]
pub async fn pick_proxies_post(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<ExtPickBody>,
) -> AppResult<Json<ApiResponse<ExtPickResponse>>> {
    let settings = state.db.get_settings()?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let (pu, pp) = state.auth.proxy_credentials();

    let filter = ProxyFilter {
        airports: body.airports,
        protocols: body.protocols,
        regions: body.regions,
        keyword: body.keyword,
        exclude_keywords: body.exclude_keywords,
        exclude_notice: body.exclude_notice,
        healthy_only: body.healthy_only,
        udp_only: body.udp_only,
        include_cooldown: false,
        max_latency_ms: body.max_latency_ms,
        exclude_ports: body.exclude_ports.into_iter().collect(),
        host_mode: body.host_mode,
    };

    let res = state.proxy_pool.pick_proxies(
        &rows,
        &active_ports,
        &settings,
        (&pu, &pp),
        addr.ip(),
        &filter,
        &body.strategy,
        body.count,
        body.fallback_unchecked,
        body.session_key.as_deref(),
    )?;
    Ok(ApiResponse::ok(res))
}

#[utoipa::path(
    get,
    path = "/ext/v1/proxies/{port}",
    tag = "Proxies",
    summary = "查询单个代理端口详情与冷却状态",
    params(
        ("port" = u16, Path, description = "本地 Mixed 代理端口号"),
        ExtPortQuery
    ),
    responses(
        (status = 200, description = "端口代理详情", body = ExtEnvelopeProxy),
        (status = 404, description = "端口不存在或未激活")
    )
)]
pub async fn get_proxy_by_port(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(port): Path<u16>,
    Query(q): Query<ExtPortQuery>,
) -> AppResult<Json<ApiResponse<ExtProxyDto>>> {
    let settings = state.db.get_settings()?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    if !active_ports.is_empty() && !active_ports.contains(&port) {
        return Err(AppError::not_found(
            "PORT_NOT_FOUND",
            "该端口当前未处于监听状态",
        ));
    }
    let row = rows
        .iter()
        .find(|r| r.port == port)
        .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "端口不存在或未绑定活跃节点"))?;

    let (host, reachable) = resolve_host_for_caller(&settings, addr.ip(), &q.host_mode);
    let (pu, pp) = state.auth.proxy_credentials();
    let (pool_status, cooldown_until, consecutive_failures) =
        state.proxy_pool.penalty_snapshot(port, Utc::now());
    let resolved_region =
        resolve_region_code(&row.node_display_name, row.egress_country_code.as_deref());
    let dto = build_ext_proxy_dto(
        row,
        &host,
        reachable,
        settings.proxy_auth_enabled,
        state.proxy_pool.expose_proxy_credentials(),
        (&pu, &pp),
        resolved_region.as_deref(),
        pool_status,
        cooldown_until,
        consecutive_failures,
    );
    Ok(ApiResponse::ok(dto))
}

#[utoipa::path(
    post,
    path = "/ext/v1/proxies/{port}/report-failure",
    tag = "Proxy Pool",
    summary = "上报代理端口失效，触发指数退避冷却熔断",
    params(
        ("port" = u16, Path, description = "发生故障的代理端口号")
    ),
    request_body(content = Option<ExtFailureReportReq>, description = "可选故障原因、建议冷却时长与异步探活标志"),
    responses(
        (status = 200, description = "冷却状态更新结果", body = ExtEnvelopeFailureReport),
        (status = 404, description = "端口不存在或未激活"),
        (status = 429, description = "单 IP 上报频率超限")
    )
)]
pub async fn report_proxy_failure(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(port): Path<u16>,
    body: Option<Json<ExtFailureReportReq>>,
) -> AppResult<Json<ApiResponse<ExtFailureReportResp>>> {
    state.proxy_pool.check_report_rate_limit(addr.ip())?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let row = rows
        .iter()
        .find(|r| r.port == port)
        .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "端口不存在或未绑定活跃节点"))?;

    let req = body.map(|b| b.0).unwrap_or_default();
    let (resp, should_probe) = state.proxy_pool.record_failure(port, &req, addr.ip());

    if should_probe {
        let hc = state.health_checker.clone();
        let node_id = row.node_id.clone();
        tokio::spawn(async move {
            let _ = hc.check_node(&node_id, false).await;
        });
    }

    Ok(ApiResponse::ok(resp))
}

#[utoipa::path(
    post,
    path = "/ext/v1/proxies/{port}/report-success",
    tag = "Proxy Pool",
    summary = "上报代理端口调用成功，清除冷却状态",
    params(
        ("port" = u16, Path, description = "调用成功的代理端口号")
    ),
    responses(
        (status = 200, description = "成功恢复结果", body = ExtEnvelopeSuccessReport),
        (status = 404, description = "端口不存在或未激活"),
        (status = 429, description = "单 IP 上报频率超限")
    )
)]
pub async fn report_proxy_success(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(port): Path<u16>,
) -> AppResult<Json<ApiResponse<ExtSuccessReportResp>>> {
    state.proxy_pool.check_report_rate_limit(addr.ip())?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    if !rows.iter().any(|r| r.port == port) {
        return Err(AppError::not_found(
            "PORT_NOT_FOUND",
            "端口不存在或未绑定活跃节点",
        ));
    }
    let resp = state.proxy_pool.record_success(port);
    Ok(ApiResponse::ok(resp))
}

#[utoipa::path(
    get,
    path = "/ext/v1/airports",
    tag = "Metadata",
    summary = "查询已启用上游源摘要与各上游源端口统计（不含订阅地址或凭据）",
    responses(
        (status = 200, description = "上游源列表", body = ExtEnvelopeAirports)
    )
)]
pub async fn list_airports(
    State(state): State<AppState>,
) -> AppResult<Json<ApiResponse<Vec<ExtAirportDto>>>> {
    let subs = state.db.list_subscriptions(false)?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let now = Utc::now();

    let mut counts: HashMap<String, (usize, usize, usize, usize)> = HashMap::new();
    for r in &rows {
        if !active_ports.is_empty() && !active_ports.contains(&r.port) {
            continue;
        }
        let entry = counts.entry(r.subscription_id.clone()).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        let (st, _, _) = state.proxy_pool.penalty_snapshot(r.port, now);
        if st == "cooldown" {
            entry.2 += 1;
        } else {
            entry.1 += 1;
        }
        if r.latest_proxy_status.as_deref() == Some("proxy_connectivity_ok") {
            entry.3 += 1;
        }
    }

    let items: Vec<ExtAirportDto> = subs
        .into_iter()
        .filter(|s| s.enabled)
        .map(|s| {
            let (total, ready, cooldown, healthy) =
                counts.get(&s.id).copied().unwrap_or((0, 0, 0, 0));
            ExtAirportDto {
                id: s.id,
                short_code: s.short_code,
                name: s.name,
                total_ports: total,
                ready_ports: ready,
                cooldown_ports: cooldown,
                healthy_ports: healthy,
                last_success_at: s.last_success_at,
            }
        })
        .collect();

    Ok(ApiResponse::ok(items))
}

#[utoipa::path(
    get,
    path = "/ext/v1/stats",
    tag = "Metadata",
    summary = "查询代理池全局统计（协议与地区分布）",
    responses(
        (status = 200, description = "代理池全局统计", body = ExtEnvelopeStats)
    )
)]
pub async fn get_stats(
    State(state): State<AppState>,
) -> AppResult<Json<ApiResponse<ExtStatsDto>>> {
    let subs = state.db.list_subscriptions(false)?;
    let rows = state.db.query_runnable_proxies_with_health()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let now = Utc::now();

    let mut total_active = 0usize;
    let mut ready = 0usize;
    let mut cooldown = 0usize;
    let mut healthy = 0usize;
    let mut unchecked = 0usize;
    let mut udp_supported = 0usize;
    let mut protocols: BTreeMap<String, usize> = BTreeMap::new();
    let mut regions: BTreeMap<String, usize> = BTreeMap::new();

    for r in &rows {
        if !active_ports.is_empty() && !active_ports.contains(&r.port) {
            continue;
        }
        total_active += 1;
        let (st, _, _) = state.proxy_pool.penalty_snapshot(r.port, now);
        if st == "cooldown" {
            cooldown += 1;
        } else {
            ready += 1;
        }
        match r.latest_proxy_status.as_deref() {
            Some("proxy_connectivity_ok") => healthy += 1,
            None => unchecked += 1,
            _ => {}
        }
        if r.udp_ok == Some(true) {
            udp_supported += 1;
        }
        *protocols.entry(r.protocol.clone()).or_insert(0) += 1;
        let reg = resolve_region_code(&r.node_display_name, r.egress_country_code.as_deref())
            .unwrap_or_else(|| "OTHER".to_string());
        *regions.entry(reg).or_insert(0) += 1;
    }

    let airports_count = subs.into_iter().filter(|s| s.enabled).count();
    Ok(ApiResponse::ok(ExtStatsDto {
        total_active_ports: total_active,
        ready_ports: ready,
        cooldown_ports: cooldown,
        healthy_ports: healthy,
        unchecked_ports: unchecked,
        udp_supported_ports: udp_supported,
        airports_count,
        protocols,
        regions,
    }))
}

#[utoipa::path(
    get,
    path = "/ext/v1/groups",
    tag = "Proxy Groups",
    summary = "查询已启用的调度分组端口（url-test / fallback / load-balance）",
    params(ExtListGroupsQuery),
    responses(
        (status = 200, description = "可用分组端口列表", body = ExtEnvelopeGroupList),
        (status = 403, description = "IP 不在白名单或外部 API 已关闭")
    )
)]
pub async fn list_ext_groups(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<ExtListGroupsQuery>,
) -> AppResult<Json<ApiResponse<ExtGroupListResponse>>> {
    let settings = state.db.get_settings()?;
    let groups = state.db.list_enabled_proxy_groups()?;
    let group_ports = state.db.get_all_group_ports()?;
    let runnable = state.db.get_runnable_nodes_with_ports()?;
    let region_hints = state.db.get_node_region_hints()?;
    let active_ports = state.mihomo.active_ports_snapshot();
    let (pu, pp) = state.auth.proxy_credentials();
    let mihomo_proxies = state.mihomo.client().get_all_proxies().await.ok();

    let display_name_by_mihomo: HashMap<String, String> = runnable
        .iter()
        .map(|(n, _)| (n.mihomo_name.clone(), n.display_name.clone()))
        .collect();

    let (host, _is_lan) = resolve_host_for_caller(&settings, addr.ip(), &q.host_mode);
    let host_port = |p: u16| -> String {
        if host.contains(':') && !host.starts_with('[') {
            format!("[{}]:{}", host, p)
        } else {
            format!("{}:{}", host, p)
        }
    };

    let expose_creds = settings.proxy_auth_enabled && settings.external_api_expose_proxy_credentials;
    let type_filter = q
        .group_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut items = Vec::new();
    for g in &groups {
        if let Some(tf) = type_filter {
            if g.group_type != tf {
                continue;
            }
        }
        let Some(&port) = group_ports.get(&g.id) else {
            continue;
        };
        let resolved = crate::proxy_groups::resolve_group_members(
            &g.group_type,
            &g.parsed_filter(),
            &g.parsed_include_node_ids(),
            &g.parsed_exclude_node_ids(),
            &g.parsed_priority_node_ids(),
            &runnable,
            &region_hints,
        );
        let now = mihomo_proxies
            .as_ref()
            .and_then(|m| m.get(&g.mihomo_name))
            .and_then(|v| v.get("now"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        let now_display_name = now.as_deref().map(|m| {
            display_name_by_mihomo
                .get(m)
                .cloned()
                .unwrap_or_else(|| m.to_string())
        });
        let hp = host_port(port);
        let (http_proxy, socks5_proxy) = if expose_creds {
            (
                format!("http://{}:{}@{}", pu, pp, hp),
                format!("socks5://{}:{}@{}", pu, pp, hp),
            )
        } else {
            (format!("http://{}", hp), format!("socks5://{}", hp))
        };

        items.push(ExtGroupDto {
            id: g.id.clone(),
            name: g.name.clone(),
            group_type: g.group_type.clone(),
            port,
            host: host.clone(),
            http_proxy,
            socks5_proxy,
            auth_enabled: settings.proxy_auth_enabled,
            username: if expose_creds { Some(pu.clone()) } else { None },
            password: if expose_creds { Some(pp.clone()) } else { None },
            member_count: resolved.member_node_ids.len(),
            is_empty: resolved.member_node_ids.is_empty(),
            active: active_ports.contains(&port),
            now,
            now_display_name,
            test_url: crate::proxy_groups::effective_test_url(g.test_url.as_deref(), &settings),
            interval_secs: g.interval_secs,
        });
    }

    let total = items.len();
    Ok(ApiResponse::ok(ExtGroupListResponse { items, total }))
}

async fn ext_healthz(State(state): State<AppState>) -> Json<ExtHealthzResp> {
    Json(ExtHealthzResp {
        status: "ok".to_string(),
        external_api_enabled: state.proxy_pool.is_enabled(),
    })
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Porvel External Proxy Pool API",
        version = "1.0.0",
        description = "面向本机与可信局域网外部服务、爬虫、脚本及 AI Agent 的独立代理发现与智能选路 API（与 127.0.0.1:8765 管理端物理隔离，基于 TCP 源 IP 白名单免登录访问）。"
    ),
    paths(
        list_proxies,
        pick_proxies_get,
        pick_proxies_post,
        get_proxy_by_port,
        report_proxy_failure,
        report_proxy_success,
        list_airports,
        get_stats,
        list_ext_groups
    ),
    components(schemas(
        ExtProxyHealthDto,
        ExtProxyDto,
        ExtProxyListResponse,
        ExtPickResponse,
        ExtPickBody,
        ExtFailureReportReq,
        ExtFailureReportResp,
        ExtSuccessReportResp,
        ExtAirportDto,
        ExtStatsDto,
        ExtGroupDto,
        ExtGroupListResponse,
        ExtMetaDoc,
        ExtErrorDoc,
        ExtEnvelopeProxyList,
        ExtEnvelopePick,
        ExtEnvelopeProxy,
        ExtEnvelopeFailureReport,
        ExtEnvelopeSuccessReport,
        ExtEnvelopeAirports,
        ExtEnvelopeStats,
        ExtEnvelopeGroupList
    )),
    tags(
        (name = "Proxies", description = "代理列表查询与端口详情"),
        (name = "Proxy Pool", description = "智能选路、失效熔断上报与恢复"),
        (name = "Proxy Groups", description = "分组调度（自动测速 / 故障转移 / 负载均衡）固定入口端口"),
        (name = "Metadata", description = "上游源摘要与代理池分布统计")
    )
)]
pub struct ExternalApiDoc;

async fn serve_openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ExternalApiDoc::openapi())
}

async fn serve_offline_docs() -> Html<&'static str> {
    Html(OFFLINE_DOCS_HTML)
}

const OFFLINE_DOCS_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Porvel External Proxy Pool API Docs (OpenAPI 3.1)</title>
<style>
  :root { --bg:#0f172a; --card:#1e293b; --border:#334155; --text:#e2e8f0; --muted:#94a3b8; --get:#0ea5e9; --post:#22c55e; --accent:#38bdf8; }
  * { box-sizing:border-box; }
  body { margin:0; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; background:var(--bg); color:var(--text); line-height:1.5; }
  header { padding:20px 28px; border-bottom:1px solid var(--border); display:flex; flex-wrap:wrap; gap:12px; align-items:center; justify-content:space-between; }
  header h1 { margin:0; font-size:20px; }
  header a { color:var(--accent); text-decoration:none; font-size:13px; border:1px solid var(--border); padding:6px 12px; border-radius:6px; }
  main { max-width:1120px; margin:20px auto; padding:0 20px 60px; }
  .desc { color:var(--muted); margin-bottom:18px; font-size:14px; }
  .ep { background:var(--card); border:1px solid var(--border); border-radius:10px; margin-bottom:14px; overflow:hidden; }
  .ep-head { padding:12px 16px; display:flex; align-items:center; gap:12px; cursor:pointer; user-select:none; }
  .method { font-weight:700; font-size:12px; padding:3px 9px; border-radius:5px; text-transform:uppercase; color:#0b1220; min-width:56px; text-align:center; }
  .GET { background:var(--get); } .POST { background:var(--post); }
  .path { font-family:ui-monospace,SFMono-Regular,Menlo,monospace; font-size:14px; font-weight:600; }
  .summary { color:var(--muted); font-size:13px; margin-left:auto; }
  .ep-body { border-top:1px solid var(--border); padding:16px; display:none; }
  .ep.open .ep-body { display:block; }
  .grid { display:grid; grid-template-columns:repeat(auto-fill,minmax(220px,1fr)); gap:10px; margin-bottom:12px; }
  label { display:block; font-size:12px; color:var(--muted); margin-bottom:4px; }
  input, textarea { width:100%; background:#0b1220; color:var(--text); border:1px solid var(--border); border-radius:6px; padding:7px 9px; font-family:ui-monospace,Menlo,monospace; font-size:12px; }
  textarea { min-height:92px; }
  .actions { display:flex; gap:10px; align-items:center; margin:10px 0; }
  button { background:var(--accent); color:#0b1220; border:none; border-radius:6px; padding:7px 14px; font-weight:600; cursor:pointer; font-size:13px; }
  button.sec { background:#334155; color:var(--text); }
  pre { background:#0b1220; border:1px solid var(--border); border-radius:8px; padding:12px; overflow:auto; max-height:360px; font-size:12px; margin:8px 0 0; }
  .tag { font-size:11px; color:var(--accent); border:1px solid var(--border); padding:2px 7px; border-radius:999px; }
</style>
</head>
<body>
<header>
  <div>
    <h1 id="title">Porvel External Proxy Pool API</h1>
    <div id="ver" style="font-size:12px;color:#94a3b8">Offline OpenAPI 3.1 Interactive Explorer</div>
  </div>
  <div style="display:flex;gap:10px">
    <a href="/ext/v1/openapi.json" target="_blank">下载 OpenAPI 3.1 JSON</a>
    <a href="/healthz" target="_blank">/healthz</a>
  </div>
</header>
<main>
  <div id="desc" class="desc">加载 OpenAPI 规范中...</div>
  <div id="endpoints"></div>
</main>
<script>
(async function() {
  const resp = await fetch('/ext/v1/openapi.json');
  const spec = await resp.json();
  document.getElementById('title').textContent = spec.info.title + ' v' + spec.info.version;
  document.getElementById('desc').textContent = spec.info.description || '';
  const container = document.getElementById('endpoints');
  const origin = window.location.origin;

  for (const [path, methods] of Object.entries(spec.paths || {})) {
    for (const [m, op] of Object.entries(methods)) {
      const method = m.toUpperCase();
      const card = document.createElement('div');
      card.className = 'ep';
      const params = op.parameters || [];
      const hasBody = !!op.requestBody;
      const tag = (op.tags && op.tags[0]) || 'API';

      card.innerHTML = `
        <div class="ep-head">
          <span class="method ${method}">${method}</span>
          <span class="path">${path}</span>
          <span class="tag">${tag}</span>
          <span class="summary">${op.summary || ''}</span>
        </div>
        <div class="ep-body">
          ${params.length ? '<div class="grid">' + params.map(p => `
            <div>
              <label>${p.name} (${p.in}${p.required ? ', 必填' : ''})</label>
              <input data-in="${p.in}" data-name="${p.name}" placeholder="${(p.description || '').replace(/"/g, '&quot;')}" />
            </div>`).join('') + '</div>' : ''}
          ${hasBody ? `<div style="margin-bottom:10px"><label>JSON Body</label><textarea class="body-input">${method === 'POST' && path.includes('/pick') ? '{\n  "strategy": "lowest_latency",\n  "count": 1,\n  "exclude_notice": true\n}' : '{\n  "reason": "timeout",\n  "trigger_health_check": false\n}'}</textarea></div>` : ''}
          <div class="actions">
            <button class="run-btn">在线测试 (Execute)</button>
            <button class="sec curl-btn">复制 curl</button>
            <span class="status" style="font-size:12px;color:#94a3b8"></span>
          </div>
          <pre class="out">点击「在线测试」查看实时返回结果</pre>
        </div>`;

      card.querySelector('.ep-head').addEventListener('click', () => card.classList.toggle('open'));

      const buildUrl = () => {
        let finalPath = path;
        const qs = new URLSearchParams();
        card.querySelectorAll('input[data-name]').forEach(inp => {
          const val = inp.value.trim();
          if (!val) return;
          if (inp.dataset.in === 'path') {
            finalPath = finalPath.replace('{' + inp.dataset.name + '}', encodeURIComponent(val));
          } else if (inp.dataset.in === 'query') {
            qs.set(inp.dataset.name, val);
          }
        });
        const qstr = qs.toString();
        return origin + finalPath + (qstr ? '?' + qstr : '');
      };

      card.querySelector('.curl-btn').addEventListener('click', async () => {
        const url = buildUrl();
        const bodyEl = card.querySelector('.body-input');
        let cmd = `curl -sS -X ${method} "${url}"`;
        if (bodyEl && bodyEl.value.trim()) {
          cmd += ` -H "Content-Type: application/json" -d '${bodyEl.value.trim().replace(/\n/g, ' ')}'`;
        }
        try { await navigator.clipboard.writeText(cmd); } catch {}
        card.querySelector('.out').textContent = cmd;
      });

      card.querySelector('.run-btn').addEventListener('click', async () => {
        const url = buildUrl();
        const out = card.querySelector('.out');
        const st = card.querySelector('.status');
        st.textContent = '请求中...';
        const opts = { method };
        const bodyEl = card.querySelector('.body-input');
        if (bodyEl && bodyEl.value.trim()) {
          opts.headers = { 'Content-Type': 'application/json' };
          opts.body = bodyEl.value;
        }
        try {
          const t0 = performance.now();
          const r = await fetch(url, opts);
          const ms = Math.round(performance.now() - t0);
          st.textContent = `HTTP ${r.status} · ${ms}ms`;
          const txt = await r.text();
          try { out.textContent = JSON.stringify(JSON.parse(txt), null, 2); } catch { out.textContent = txt; }
        } catch (err) {
          st.textContent = '请求异常';
          out.textContent = String(err);
        }
      });

      container.appendChild(card);
    }
  }
})();
</script>
</body>
</html>
"##;

pub fn build_external_router(state: AppState) -> Router {
    let data_routes = Router::new()
        .route("/proxies", get(list_proxies))
        .route(
            "/proxies/pick",
            get(pick_proxies_get).post(pick_proxies_post),
        )
        .route("/proxies/:port", get(get_proxy_by_port))
        .route("/proxies/:port/report-failure", post(report_proxy_failure))
        .route("/proxies/:port/report-success", post(report_proxy_success))
        .route("/airports", get(list_airports))
        .route("/stats", get(get_stats))
        .route("/groups", get(list_ext_groups))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ext_access_middleware,
        ));

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers(Any);

    Router::new()
        .nest("/ext/v1", data_routes)
        .route("/ext/v1/openapi.json", get(serve_openapi_json))
        .route("/ext/v1/docs", get(serve_offline_docs))
        .route("/ext/v1/docs/", get(serve_offline_docs))
        .route("/healthz", get(ext_healthz))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ip_whitelist_only_middleware,
        ))
        .with_state(state)
        .layer(cors)
        .fallback(|| async {
            let body = ApiResponse::<serde_json::Value> {
                data: None,
                meta: ResponseMeta {
                    request_id: format!("req_{}", uuid::Uuid::new_v4().simple()),
                },
                error: Some(ApiErrorBody {
                    code: "NOT_FOUND".to_string(),
                    message: "接口路径不存在，请访问 /ext/v1/docs 查看外部 API 文档".to_string(),
                    details: json!({}),
                }),
            };
            (axum::http::StatusCode::NOT_FOUND, Json(body))
        })
}
