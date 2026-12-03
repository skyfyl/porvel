use crate::auth::redact_error_message;
use crate::error::{AppError, AppResult};
use crate::models::{RunnableProxyRow, SystemSettings};
use crate::net_acl::{
    canonical_ip, format_host_port, is_ip_allowed, parse_whitelist, IpCidr,
    DEFAULT_EXTERNAL_IP_WHITELIST,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use utoipa::ToSchema;

const MAX_RR_BUCKETS: usize = 1024;
const MAX_RATE_LIMIT_BUCKETS: usize = 2048;
const REPORT_LIMIT_PER_MIN: u32 = 120;
const PROBE_DEDUP_SECS: i64 = 60;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtProxyHealthDto {
    pub listener_status: Option<String>,
    pub proxy_status: Option<String>,
    pub udp_ok: Option<bool>,
    pub latency_ms: Option<i64>,
    pub egress_ip: Option<String>,
    pub checked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtProxyDto {
    pub port: u16,
    pub host: String,
    pub http_proxy: String,
    pub socks5_proxy: String,
    pub auth_required: bool,
    pub reachable_from_caller: bool,
    pub airport_id: String,
    pub airport_code: String,
    pub airport_name: String,
    pub node_id: String,
    pub node_name: String,
    pub protocol: String,
    pub udp_configured: bool,
    pub udp_ok: Option<bool>,
    pub region: Option<String>,
    pub pool_status: String, // "ready" | "cooldown"
    pub cooldown_until: Option<String>,
    pub consecutive_failures: u32,
    pub health: ExtProxyHealthDto,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtProxyListResponse {
    pub items: Vec<ExtProxyDto>,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtPickResponse {
    pub strategy: String,
    pub matched_pool_size: usize,
    pub selection_note: Option<String>,
    pub proxy: ExtProxyDto,
    pub proxies: Vec<ExtProxyDto>,
}

#[derive(Debug, Clone, Deserialize, ToSchema, Default)]
pub struct ExtFailureReportReq {
    /// Short failure reason (e.g. "connect_timeout", "tls_reset")
    pub reason: Option<String>,
    /// Optional target URL/host that failed (redacted before logging)
    pub target: Option<String>,
    /// Optional suggested cooldown duration in seconds (clamped to server max)
    pub cooldown_seconds: Option<u64>,
    /// Whether to schedule a deduplicated background health check on this port
    #[serde(default)]
    pub trigger_health_check: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtFailureReportResp {
    pub port: u16,
    pub pool_status: String,
    pub consecutive_failures: u32,
    pub cooldown_seconds: u64,
    pub cooldown_until: Option<String>,
    pub health_check_scheduled: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtSuccessReportResp {
    pub port: u16,
    pub pool_status: String,
    pub cleared_cooldown: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtAirportDto {
    pub id: String,
    pub short_code: String,
    pub name: String,
    pub total_ports: usize,
    pub ready_ports: usize,
    pub cooldown_ports: usize,
    pub healthy_ports: usize,
    pub last_success_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExtStatsDto {
    pub total_active_ports: usize,
    pub ready_ports: usize,
    pub cooldown_ports: usize,
    pub healthy_ports: usize,
    pub unchecked_ports: usize,
    pub udp_supported_ports: usize,
    pub airports_count: usize,
    pub protocols: BTreeMap<String, usize>,
    pub regions: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CooldownEntryDto {
    pub port: u16,
    pub consecutive_failures: u32,
    pub total_failures: u64,
    pub cooldown_until: String,
    pub remaining_seconds: i64,
    pub last_failure_reason: Option<String>,
    pub last_reporter_ip: Option<String>,
    pub last_reported_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProxyFilter {
    pub airports: Vec<String>,
    pub protocols: Vec<String>,
    pub regions: Vec<String>,
    pub keyword: Option<String>,
    pub exclude_keywords: Vec<String>,
    pub exclude_notice: bool,
    pub healthy_only: bool,
    pub udp_only: bool,
    pub include_cooldown: bool,
    pub max_latency_ms: Option<i64>,
    pub exclude_ports: HashSet<u16>,
    pub host_mode: String,
}

#[derive(Debug, Clone)]
struct AclSnapshot {
    enabled: bool,
    rules: Vec<IpCidr>,
    cooldown_base_secs: u64,
    cooldown_max_secs: u64,
    failure_threshold: u32,
    expose_creds: bool,
}

#[derive(Debug, Clone)]
struct PortPenaltyState {
    consecutive_failures: u32,
    total_failures: u64,
    cooldown_until: Option<DateTime<Utc>>,
    last_failure_reason: Option<String>,
    last_reporter_ip: Option<String>,
    last_reported_at: Option<DateTime<Utc>>,
    last_probe_triggered_at: Option<DateTime<Utc>>,
}

pub struct ProxyPoolService {
    acl: RwLock<AclSnapshot>,
    penalties: RwLock<HashMap<u16, PortPenaltyState>>,
    rr_cursors: RwLock<HashMap<String, Arc<AtomicUsize>>>,
    rate_limits: RwLock<HashMap<IpAddr, (Instant, u32)>>,
}

impl ProxyPoolService {
    pub fn new(settings: &SystemSettings) -> Self {
        let snapshot = build_acl_snapshot(settings);
        Self {
            acl: RwLock::new(snapshot),
            penalties: RwLock::new(HashMap::new()),
            rr_cursors: RwLock::new(HashMap::new()),
            rate_limits: RwLock::new(HashMap::new()),
        }
    }

    pub fn refresh_from_settings(&self, settings: &SystemSettings) {
        let snapshot = build_acl_snapshot(settings);
        *self.acl.write().unwrap() = snapshot;
    }

    pub fn is_enabled(&self) -> bool {
        self.acl.read().unwrap().enabled
    }

    pub fn expose_proxy_credentials(&self) -> bool {
        self.acl.read().unwrap().expose_creds
    }

    /// Checks IP whitelist only (used for /healthz, /openapi.json, /docs).
    pub fn check_ip_allowed(&self, peer_ip: IpAddr) -> AppResult<()> {
        let acl = self.acl.read().unwrap();
        if !is_ip_allowed(peer_ip, &acl.rules) {
            tracing::warn!(peer_ip = %canonical_ip(peer_ip), "External API rejected non-whitelisted IP");
            return Err(AppError::forbidden(
                "IP_NOT_ALLOWED",
                "来源 IP 不在外部 API 白名单内",
            ));
        }
        Ok(())
    }

    /// Checks both IP whitelist and external_api_enabled switch.
    pub fn check_access(&self, peer_ip: IpAddr) -> AppResult<()> {
        let acl = self.acl.read().unwrap();
        if !is_ip_allowed(peer_ip, &acl.rules) {
            tracing::warn!(peer_ip = %canonical_ip(peer_ip), "External API rejected non-whitelisted IP");
            return Err(AppError::forbidden(
                "IP_NOT_ALLOWED",
                "来源 IP 不在外部 API 白名单内",
            ));
        }
        if !acl.enabled {
            return Err(AppError::forbidden(
                "EXTERNAL_API_DISABLED",
                "外部 API 已在系统设置中关闭",
            ));
        }
        Ok(())
    }

    /// Per-IP fixed-window rate limiter for failure/success reporting endpoints.
    pub fn check_report_rate_limit(&self, peer_ip: IpAddr) -> AppResult<()> {
        let ip = canonical_ip(peer_ip);
        let now = Instant::now();
        let mut map = self.rate_limits.write().unwrap();
        if map.len() > MAX_RATE_LIMIT_BUCKETS {
            map.retain(|_, (ts, _)| now.duration_since(*ts) < Duration::from_secs(60));
        }
        let entry = map.entry(ip).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(60) {
            *entry = (now, 1);
            return Ok(());
        }
        entry.1 += 1;
        if entry.1 > REPORT_LIMIT_PER_MIN {
            return Err(AppError::Api {
                status: axum::http::StatusCode::TOO_MANY_REQUESTS,
                code: "RATE_LIMITED".to_string(),
                message: "上报请求过于频繁，请稍后重试".to_string(),
                details: serde_json::json!({ "limit_per_minute": REPORT_LIMIT_PER_MIN }),
            });
        }
        Ok(())
    }

    /// Returns (pool_status, cooldown_until, consecutive_failures) for a port at `now`.
    pub fn penalty_snapshot(&self, port: u16, now: DateTime<Utc>) -> (&'static str, Option<DateTime<Utc>>, u32) {
        let map = self.penalties.read().unwrap();
        let Some(st) = map.get(&port) else {
            return ("ready", None, 0);
        };
        if let Some(until) = st.cooldown_until {
            if until > now {
                return ("cooldown", Some(until), st.consecutive_failures);
            }
        }
        ("ready", None, st.consecutive_failures)
    }

    pub fn active_cooldown_count(&self) -> usize {
        let now = Utc::now();
        let map = self.penalties.read().unwrap();
        map.values()
            .filter(|st| st.cooldown_until.map(|u| u > now).unwrap_or(false))
            .count()
    }

    pub fn list_active_cooldowns(&self) -> Vec<CooldownEntryDto> {
        let now = Utc::now();
        let map = self.penalties.read().unwrap();
        let mut items: Vec<CooldownEntryDto> = map
            .iter()
            .filter_map(|(&port, st)| {
                let until = st.cooldown_until?;
                if until <= now {
                    return None;
                }
                let remaining = (until - now).num_seconds().max(0);
                Some(CooldownEntryDto {
                    port,
                    consecutive_failures: st.consecutive_failures,
                    total_failures: st.total_failures,
                    cooldown_until: until.to_rfc3339(),
                    remaining_seconds: remaining,
                    last_failure_reason: st.last_failure_reason.clone(),
                    last_reporter_ip: st.last_reporter_ip.clone(),
                    last_reported_at: st.last_reported_at.map(|t| t.to_rfc3339()),
                })
            })
            .collect();
        items.sort_by_key(|c| c.port);
        items
    }

    pub fn clear_cooldown(&self, port: Option<u16>) -> usize {
        let mut map = self.penalties.write().unwrap();
        match port {
            Some(p) => usize::from(map.remove(&p).is_some()),
            None => {
                let n = map.len();
                map.clear();
                n
            }
        }
    }

    /// Records a failure report for `port`, returning response and whether a background probe should be spawned.
    pub fn record_failure(
        &self,
        port: u16,
        req: &ExtFailureReportReq,
        reporter_ip: IpAddr,
    ) -> (ExtFailureReportResp, bool) {
        let (base_secs, max_secs, threshold) = {
            let acl = self.acl.read().unwrap();
            (
                acl.cooldown_base_secs,
                acl.cooldown_max_secs,
                acl.failure_threshold,
            )
        };
        let now = Utc::now();
        let clean_reason = req
            .reason
            .as_deref()
            .map(|r| {
                let redacted = redact_error_message(r.trim());
                redacted.chars().take(128).collect::<String>()
            })
            .filter(|s| !s.is_empty());

        let mut map = self.penalties.write().unwrap();
        let st = map.entry(port).or_insert_with(|| PortPenaltyState {
            consecutive_failures: 0,
            total_failures: 0,
            cooldown_until: None,
            last_failure_reason: None,
            last_reporter_ip: None,
            last_reported_at: None,
            last_probe_triggered_at: None,
        });

        st.consecutive_failures = st.consecutive_failures.saturating_add(1);
        st.total_failures = st.total_failures.saturating_add(1);
        st.last_failure_reason = clean_reason;
        st.last_reporter_ip = Some(canonical_ip(reporter_ip).to_string());
        st.last_reported_at = Some(now);

        let (pool_status, cooldown_seconds, cooldown_until) =
            if st.consecutive_failures >= threshold {
                let exp = st.consecutive_failures.saturating_sub(threshold).min(10);
                let computed = base_secs
                    .saturating_mul(1u64 << exp)
                    .clamp(10, max_secs);
                let final_secs = req
                    .cooldown_seconds
                    .map(|s| s.clamp(10, max_secs))
                    .unwrap_or(computed);
                let until = now + ChronoDuration::seconds(final_secs as i64);
                st.cooldown_until = Some(until);
                ("cooldown".to_string(), final_secs, Some(until.to_rfc3339()))
            } else {
                ("ready".to_string(), 0, None)
            };

        let should_probe = if req.trigger_health_check {
            let allow = st
                .last_probe_triggered_at
                .map(|last| (now - last).num_seconds() >= PROBE_DEDUP_SECS)
                .unwrap_or(true);
            if allow {
                st.last_probe_triggered_at = Some(now);
            }
            allow
        } else {
            false
        };

        (
            ExtFailureReportResp {
                port,
                pool_status,
                consecutive_failures: st.consecutive_failures,
                cooldown_seconds,
                cooldown_until,
                health_check_scheduled: should_probe,
            },
            should_probe,
        )
    }

    pub fn record_success(&self, port: u16) -> ExtSuccessReportResp {
        let now = Utc::now();
        let mut map = self.penalties.write().unwrap();
        let cleared = map
            .get(&port)
            .and_then(|st| st.cooldown_until)
            .map(|u| u > now)
            .unwrap_or(false);
        map.remove(&port);
        ExtSuccessReportResp {
            port,
            pool_status: "ready".to_string(),
            cleared_cooldown: cleared,
        }
    }

    pub fn mark_recovered_by_health_check(&self, port: u16) {
        let mut map = self.penalties.write().unwrap();
        if map.remove(&port).is_some() {
            tracing::info!(port = port, "Cleared proxy cooldown after health check succeeded");
        }
    }

    /// Converts runnable DB rows (intersected with live Mihomo active ports) into filtered ExtProxyDto list.
    pub fn build_filtered_proxies(
        &self,
        rows: &[RunnableProxyRow],
        active_ports: &HashSet<u16>,
        settings: &SystemSettings,
        proxy_creds: (&str, &str),
        peer_ip: IpAddr,
        filter: &ProxyFilter,
    ) -> (Vec<ExtProxyDto>, Option<DateTime<Utc>>, usize) {
        let now = Utc::now();
        let (host, reachable) = resolve_host_for_caller(settings, peer_ip, &filter.host_mode);
        let expose_creds = self.expose_proxy_credentials();
        let auth_required = settings.proxy_auth_enabled;

        let norm_airports: Vec<String> = filter
            .airports
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let norm_protocols: Vec<String> = filter
            .protocols
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let norm_regions: Vec<String> = filter
            .regions
            .iter()
            .map(|s| normalize_region_filter(s))
            .filter(|s| !s.is_empty())
            .collect();
        let kw_lower = filter
            .keyword
            .as_deref()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());
        let ex_kws: Vec<String> = filter
            .exclude_keywords
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let mut earliest_recovery: Option<DateTime<Utc>> = None;
        let mut cooled_matched_count = 0usize;
        let mut out = Vec::new();

        for row in rows {
            if !active_ports.is_empty() && !active_ports.contains(&row.port) {
                continue;
            }
            if filter.exclude_ports.contains(&row.port) {
                continue;
            }
            if filter.exclude_notice && is_notice_node(&row.node_display_name) {
                continue;
            }
            if !norm_airports.is_empty()
                && !norm_airports.iter().any(|a| {
                    row.subscription_id.to_lowercase() == *a
                        || row.subscription_short_code.to_lowercase() == *a
                        || row.subscription_name.to_lowercase().contains(a)
                })
            {
                continue;
            }
            if !norm_protocols.is_empty()
                && !norm_protocols
                    .iter()
                    .any(|p| row.protocol.eq_ignore_ascii_case(p))
            {
                continue;
            }
            let resolved_region = resolve_region_code(
                &row.node_display_name,
                row.egress_country_code.as_deref(),
            );
            if !norm_regions.is_empty() {
                let matched_region = norm_regions.iter().any(|r| {
                    resolved_region.as_deref().map(|ir| ir == r.as_str()).unwrap_or(false)
                        || row.node_display_name.to_lowercase().contains(&r.to_lowercase())
                        || row
                            .egress_region
                            .as_deref()
                            .map(|er| er.to_lowercase().contains(&r.to_lowercase()))
                            .unwrap_or(false)
                });
                if !matched_region {
                    continue;
                }
            }
            if let Some(ref kw) = kw_lower {
                if !row.node_display_name.to_lowercase().contains(kw) {
                    continue;
                }
            }
            if !ex_kws.is_empty() {
                let dn_lower = row.node_display_name.to_lowercase();
                if ex_kws.iter().any(|ek| dn_lower.contains(ek)) {
                    continue;
                }
            }
            if let Some(max_lat) = filter.max_latency_ms {
                match row.latest_latency_ms {
                    Some(lat) if lat <= max_lat => {}
                    _ => continue,
                }
            }
            if filter.healthy_only
                && row.latest_proxy_status.as_deref() != Some("proxy_connectivity_ok")
            {
                continue;
            }
            if filter.udp_only && row.udp_ok != Some(true) {
                continue;
            }

            let (pool_status, cooldown_until, consecutive_failures) =
                self.penalty_snapshot(row.port, now);
            if pool_status == "cooldown" {
                cooled_matched_count += 1;
                if let Some(u) = cooldown_until {
                    earliest_recovery = Some(match earliest_recovery {
                        Some(cur) if cur < u => cur,
                        _ => u,
                    });
                }
                if !filter.include_cooldown {
                    continue;
                }
            }

            let dto = build_ext_proxy_dto(
                row,
                &host,
                reachable,
                auth_required,
                expose_creds,
                proxy_creds,
                resolved_region.as_deref(),
                pool_status,
                cooldown_until,
                consecutive_failures,
            );
            out.push(dto);
        }

        (out, earliest_recovery, cooled_matched_count)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pick_proxies(
        &self,
        rows: &[RunnableProxyRow],
        active_ports: &HashSet<u16>,
        settings: &SystemSettings,
        proxy_creds: (&str, &str),
        peer_ip: IpAddr,
        filter: &ProxyFilter,
        strategy: &str,
        count: usize,
        fallback_unchecked: bool,
        session_key: Option<&str>,
    ) -> AppResult<ExtPickResponse> {
        let count = count.clamp(1, 20);
        if !matches!(
            strategy,
            "lowest_latency" | "round_robin" | "random" | "sticky"
        ) {
            return Err(AppError::bad_request(
                "INVALID_STRATEGY",
                "strategy 仅支持 lowest_latency, round_robin, random, sticky",
            ));
        }
        if strategy == "sticky"
            && session_key
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
        {
            return Err(AppError::bad_request(
                "INVALID_PARAM",
                "strategy=sticky 时必须提供非空的 session_key",
            ));
        }

        let (mut candidates, mut earliest_recovery, mut cooled_count) = self
            .build_filtered_proxies(rows, active_ports, settings, proxy_creds, peer_ip, filter);
        let mut selection_note: Option<String> = None;

        // Cold-start fallback: if healthy_only=true yielded nothing and fallback_unchecked=true,
        // accept nodes that have never failed (proxy_status is None or proxy_connectivity_ok).
        if candidates.is_empty() && filter.healthy_only && fallback_unchecked {
            let mut relaxed = filter.clone();
            relaxed.healthy_only = false;
            let (relaxed_all, er2, cc2) = self.build_filtered_proxies(
                rows,
                active_ports,
                settings,
                proxy_creds,
                peer_ip,
                &relaxed,
            );
            candidates = relaxed_all
                .into_iter()
                .filter(|p| {
                    p.health.proxy_status.is_none()
                        || p.health.proxy_status.as_deref() == Some("proxy_connectivity_ok")
                })
                .collect();
            if !candidates.is_empty() {
                selection_note = Some("fallback_to_unchecked".to_string());
            } else {
                earliest_recovery = earliest_recovery.or(er2);
                cooled_count = cooled_count.max(cc2);
            }
        }

        if candidates.is_empty() {
            return Err(AppError::Api {
                status: axum::http::StatusCode::SERVICE_UNAVAILABLE,
                code: "NO_PROXY_AVAILABLE".to_string(),
                message: "当前筛选条件下暂无可用代理节点".to_string(),
                details: serde_json::json!({
                    "cooldown_count": cooled_count,
                    "earliest_recovery_at": earliest_recovery.map(|t| t.to_rfc3339())
                }),
            });
        }

        let matched_pool_size = candidates.len();
        let selected: Vec<ExtProxyDto> = match strategy {
            "lowest_latency" => {
                candidates.sort_by_key(|p| (p.health.latency_ms.unwrap_or(i64::MAX), p.port));
                candidates.into_iter().take(count).collect()
            }
            "round_robin" => {
                candidates.sort_by_key(|p| p.port);
                let bucket_key = format!(
                    "{}|{}|{}",
                    filter.airports.join(","),
                    filter.protocols.join(","),
                    filter.regions.join(",")
                );
                let cursor = self.get_rr_cursor(&bucket_key);
                let start = cursor.fetch_add(count, Ordering::Relaxed) % candidates.len();
                let take_n = count.min(candidates.len());
                let mut res = Vec::with_capacity(take_n);
                for i in 0..take_n {
                    res.push(candidates[(start + i) % candidates.len()].clone());
                }
                res
            }
            "random" => {
                let mut rng = rand::thread_rng();
                let take_n = count.min(candidates.len());
                candidates
                    .choose_multiple(&mut rng, take_n)
                    .cloned()
                    .collect()
            }
            "sticky" => {
                let key = session_key.unwrap_or_default().trim();
                // Rendezvous hashing: sort candidates by SHA256(key + ":" + port)
                candidates.sort_by(|a, b| {
                    let ha = sticky_hash(key, a.port);
                    let hb = sticky_hash(key, b.port);
                    ha.cmp(&hb)
                });
                candidates.into_iter().take(count).collect()
            }
            _ => unreachable!(),
        };

        let first = selected[0].clone();
        Ok(ExtPickResponse {
            strategy: strategy.to_string(),
            matched_pool_size,
            selection_note,
            proxy: first,
            proxies: selected,
        })
    }

    fn get_rr_cursor(&self, key: &str) -> Arc<AtomicUsize> {
        {
            let map = self.rr_cursors.read().unwrap();
            if let Some(c) = map.get(key) {
                return Arc::clone(c);
            }
        }
        let mut map = self.rr_cursors.write().unwrap();
        if map.len() >= MAX_RR_BUCKETS {
            map.clear();
        }
        Arc::clone(
            map.entry(key.to_string())
                .or_insert_with(|| Arc::new(AtomicUsize::new(0))),
        )
    }
}

fn sticky_hash(session_key: &str, port: u16) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(session_key.as_bytes());
    h.update(b":");
    h.update(port.to_be_bytes());
    h.finalize().into()
}

fn build_acl_snapshot(settings: &SystemSettings) -> AclSnapshot {
    let rules = parse_whitelist(&settings.external_api_ip_whitelist)
        .unwrap_or_else(|_| parse_whitelist(DEFAULT_EXTERNAL_IP_WHITELIST).unwrap());
    let base = settings.external_api_cooldown_base_secs.clamp(10, 3600) as u64;
    let max = settings
        .external_api_cooldown_max_secs
        .clamp(base as i64, 86400) as u64;
    let threshold = settings.external_api_failure_threshold.clamp(1, 10) as u32;
    AclSnapshot {
        enabled: settings.external_api_enabled,
        rules,
        cooldown_base_secs: base,
        cooldown_max_secs: max,
        failure_threshold: threshold,
        expose_creds: settings.external_api_expose_proxy_credentials,
    }
}

/// Resolves the proxy host address for the caller and whether the bound listener is reachable from caller's IP.
pub fn resolve_host_for_caller(
    settings: &SystemSettings,
    peer_ip: IpAddr,
    host_mode: &str,
) -> (String, bool) {
    let peer = canonical_ip(peer_ip);
    let is_wildcard = settings.listen_ip.is_empty()
        || settings.listen_ip == "0.0.0.0"
        || settings.listen_ip == "::";

    if !is_wildcard {
        let bound_loopback = settings.listen_ip == "127.0.0.1" || settings.listen_ip == "::1";
        let reachable = !bound_loopback || peer.is_loopback();
        return (settings.listen_ip.clone(), reachable);
    }

    let host = match host_mode {
        "local" => "127.0.0.1".to_string(),
        "lan" => settings.lan_ip.clone(),
        _ => {
            if peer.is_loopback() {
                "127.0.0.1".to_string()
            } else {
                settings.lan_ip.clone()
            }
        }
    };
    (host, true)
}

#[allow(clippy::too_many_arguments)]
pub fn build_ext_proxy_dto(
    row: &RunnableProxyRow,
    host: &str,
    reachable_from_caller: bool,
    auth_required: bool,
    expose_creds: bool,
    proxy_creds: (&str, &str),
    region: Option<&str>,
    pool_status: &str,
    cooldown_until: Option<DateTime<Utc>>,
    consecutive_failures: u32,
) -> ExtProxyDto {
    let hp = format_host_port(host, row.port);
    let (http_proxy, socks5_proxy) = if auth_required && expose_creds {
        let (pu, pp) = proxy_creds;
        (
            format!("http://{}:{}@{}", pu, pp, hp),
            format!("socks5://{}:{}@{}", pu, pp, hp),
        )
    } else {
        (format!("http://{}", hp), format!("socks5://{}", hp))
    };
    ExtProxyDto {
        port: row.port,
        host: host.to_string(),
        http_proxy,
        socks5_proxy,
        auth_required,
        reachable_from_caller,
        airport_id: row.subscription_id.clone(),
        airport_code: row.subscription_short_code.clone(),
        airport_name: row.subscription_name.clone(),
        node_id: row.node_id.clone(),
        node_name: row.node_display_name.clone(),
        protocol: row.protocol.clone(),
        udp_configured: row.udp_configured,
        udp_ok: row.udp_ok,
        region: region.map(|s| s.to_string()),
        pool_status: pool_status.to_string(),
        cooldown_until: cooldown_until.map(|t| t.to_rfc3339()),
        consecutive_failures,
        health: ExtProxyHealthDto {
            listener_status: row.latest_listener_status.clone(),
            proxy_status: row.latest_proxy_status.clone(),
            udp_ok: row.udp_ok,
            latency_ms: row.latest_latency_ms,
            egress_ip: row.latest_egress_ip.clone(),
            checked_at: row.latest_checked_at.clone(),
        },
    }
}

pub fn is_notice_node(display_name: &str) -> bool {
    const NOTICE_KEYWORDS: &[&str] = &[
        "剩余",
        "流量",
        "到期",
        "过期",
        "重置",
        "官网",
        "网址",
        "回家页",
        "套餐",
        "续费",
        "失联",
        "通知",
        "公告",
        "更新订阅",
    ];
    NOTICE_KEYWORDS.iter().any(|kw| display_name.contains(kw))
}

pub fn infer_region(display_name: &str) -> Option<&'static str> {
    if is_notice_node(display_name) {
        return None;
    }
    let rules: &[(&str, &[&str], &[&str])] = &[
        ("HK", &["🇭🇰", "香港", "hong kong", "hongkong"], &["hk"]),
        ("MO", &["🇲🇴", "澳门", "澳門", "macau", "macao"], &["mo"]),
        ("TW", &["🇹🇼", "台湾", "台灣", "台北", "台中", "高雄", "彰化", "taiwan", "taipei"], &["tw"]),
        ("JP", &["🇯🇵", "日本", "东京", "東京", "大阪", "埼玉", "japan", "tokyo", "osaka"], &["jp"]),
        ("SG", &["🇸🇬", "新加坡", "狮城", "singapore"], &["sg"]),
        (
            "US",
            &[
                "🇺🇸", "美国", "美國", "洛杉矶", "硅谷", "圣何塞", "西雅图", "纽约",
                "达拉斯", "芝加哥", "迈阿密", "凤凰城", "俄勒冈", "弗吉尼亚", "华盛顿",
                "united states", "america", "los angeles", "san jose", "seattle", "new york",
            ],
            &["us", "usa"],
        ),
        ("UK", &["🇬🇧", "英国", "英國", "伦敦", "united kingdom", "britain", "london"], &["uk", "gb"]),
        ("DE", &["🇩🇪", "德国", "德國", "法兰克福", "柏林", "germany", "frankfurt"], &["de"]),
        ("KR", &["🇰🇷", "韩国", "韓國", "首尔", "春川", "korea", "seoul"], &["kr"]),
        ("FR", &["🇫🇷", "法国", "法國", "巴黎", "马赛", "france", "paris"], &["fr"]),
        ("NL", &["🇳🇱", "荷兰", "荷蘭", "阿姆斯特丹", "netherlands", "amsterdam"], &["nl"]),
        ("CA", &["🇨🇦", "加拿大", "多伦多", "温哥华", "蒙特利尔", "canada", "toronto", "vancouver"], &["ca"]),
        ("AU", &["🇦🇺", "澳大利亚", "澳洲", "悉尼", "墨尔本", "australia", "sydney"], &["au"]),
        ("IN", &["🇮🇳", "印度", "孟买", "班加罗尔", "india", "mumbai"], &["in"]),
        ("TR", &["🇹🇷", "土耳其", "伊斯坦布尔", "turkey", "istanbul"], &["tr"]),
        ("RU", &["🇷🇺", "俄罗斯", "莫斯科", "圣彼得堡", "russia", "moscow"], &["ru"]),
        ("VN", &["🇻🇳", "越南", "河内", "胡志明", "vietnam"], &["vn"]),
        ("TH", &["🇹🇭", "泰国", "曼谷", "thailand", "bangkok"], &["th"]),
        ("MY", &["🇲🇾", "马来西亚", "马来", "吉隆坡", "malaysia"], &["my"]),
        ("PH", &["🇵🇭", "菲律宾", "马尼拉", "philippines"], &["ph"]),
        ("ID", &["🇮🇩", "印尼", "印度尼西亚", "雅加达", "indonesia", "jakarta"], &["id"]),
        ("BR", &["🇧🇷", "巴西", "圣保罗", "brazil"], &["br"]),
        ("AR", &["🇦🇷", "阿根廷", "argentina"], &["ar"]),
        ("CH", &["🇨🇭", "瑞士", "苏黎世", "switzerland", "zurich"], &["ch"]),
        ("IT", &["🇮🇹", "意大利", "米兰", "italy", "milan"], &["it"]),
        ("ES", &["🇪🇸", "西班牙", "马德里", "spain", "madrid"], &["es"]),
        ("SE", &["🇸🇪", "瑞典", "斯德哥尔摩", "sweden"], &["se"]),
        ("NO", &["🇳🇴", "挪威", "norway"], &["no"]),
        ("FI", &["🇫🇮", "芬兰", "赫尔辛基", "finland"], &["fi"]),
        ("PL", &["🇵🇱", "波兰", "华沙", "poland"], &["pl"]),
        ("AE", &["🇦🇪", "阿联酋", "迪拜", "dubai", "uae"], &["ae"]),
        ("IE", &["🇮🇪", "爱尔兰", "都柏林", "ireland", "dublin"], &["ie"]),
        ("NZ", &["🇳🇿", "新西兰", "奥克兰", "new zealand"], &["nz"]),
        ("MX", &["🇲🇽", "墨西哥", "mexico"], &["mx"]),
        ("ZA", &["🇿🇦", "南非", "south africa"], &["za"]),
        ("IL", &["🇮🇱", "以色列", "israel"], &["il"]),
        ("UA", &["🇺🇦", "乌克兰", "ukraine"], &["ua"]),
    ];

    let lower = display_name.to_lowercase();
    for &(code, substrings, tokens) in rules {
        if substrings.iter().any(|s| lower.contains(s)) {
            return Some(code);
        }
        if has_ascii_token(&lower, tokens) {
            return Some(code);
        }
    }
    None
}

pub fn normalize_country_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_uppercase();
    if trimmed.len() == 2 && trimmed.bytes().all(|b| b.is_ascii_alphabetic()) {
        if trimmed == "GB" {
            return Some("UK".to_string());
        }
        return Some(trimmed);
    }
    None
}

pub fn region_label(code: &str) -> Option<&'static str> {
    match code.trim().to_uppercase().as_str() {
        "HK" => Some("香港"),
        "MO" => Some("澳门"),
        "TW" => Some("台湾"),
        "JP" => Some("日本"),
        "SG" => Some("新加坡"),
        "US" => Some("美国"),
        "UK" | "GB" => Some("英国"),
        "DE" => Some("德国"),
        "KR" => Some("韩国"),
        "FR" => Some("法国"),
        "NL" => Some("荷兰"),
        "CA" => Some("加拿大"),
        "AU" => Some("澳大利亚"),
        "IN" => Some("印度"),
        "TR" => Some("土耳其"),
        "RU" => Some("俄罗斯"),
        "VN" => Some("越南"),
        "TH" => Some("泰国"),
        "MY" => Some("马来西亚"),
        "PH" => Some("菲律宾"),
        "ID" => Some("印尼"),
        "BR" => Some("巴西"),
        "AR" => Some("阿根廷"),
        "CH" => Some("瑞士"),
        "IT" => Some("意大利"),
        "ES" => Some("西班牙"),
        "SE" => Some("瑞典"),
        "NO" => Some("挪威"),
        "FI" => Some("芬兰"),
        "PL" => Some("波兰"),
        "AE" => Some("阿联酋"),
        "IE" => Some("爱尔兰"),
        "NZ" => Some("新西兰"),
        "MX" => Some("墨西哥"),
        "ZA" => Some("南非"),
        "IL" => Some("以色列"),
        "UA" => Some("乌克兰"),
        "AT" => Some("奥地利"),
        "BE" => Some("比利时"),
        "CZ" => Some("捷克"),
        "DK" => Some("丹麦"),
        "PT" => Some("葡萄牙"),
        "GR" => Some("希腊"),
        "RO" => Some("罗马尼亚"),
        "BG" => Some("保加利亚"),
        "HU" => Some("匈牙利"),
        "CL" => Some("智利"),
        "CO" => Some("哥伦比亚"),
        "KZ" => Some("哈萨克斯坦"),
        "CN" => Some("中国"),
        _ => None,
    }
}

pub fn resolve_region_code(
    display_name: &str,
    egress_country_code: Option<&str>,
) -> Option<String> {
    if let Some(cc) = egress_country_code.and_then(normalize_country_code) {
        return Some(cc);
    }
    infer_region(display_name).map(|s| s.to_string())
}

/// Resolves (region_code, region_name, region_source) preferring GeoIP over display name inference.
pub fn resolve_node_region(
    display_name: &str,
    egress_country_code: Option<&str>,
    egress_region: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    if let Some(cc) = egress_country_code.and_then(normalize_country_code) {
        let name = egress_region
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| region_label(&cc).map(|s| s.to_string()))
            .unwrap_or_else(|| cc.clone());
        return (Some(cc), Some(name), Some("geoip".to_string()));
    }
    if let Some(code) = infer_region(display_name) {
        let name = region_label(code).unwrap_or(code).to_string();
        return (
            Some(code.to_string()),
            Some(name),
            Some("name".to_string()),
        );
    }
    (None, None, None)
}

fn has_ascii_token(lower: &str, tokens: &[&str]) -> bool {
    for part in lower.split(|c: char| !c.is_ascii_alphabetic()) {
        if !part.is_empty() && tokens.contains(&part) {
            return true;
        }
    }
    false
}

pub fn normalize_region_filter(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(code) = infer_region(trimmed) {
        return code.to_string();
    }
    trimmed.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_settings() -> SystemSettings {
        SystemSettings {
            port_pool_start: 20000,
            port_pool_end: 29999,
            group_port_pool_start: 30000,
            group_port_pool_end: 30999,
            delete_grace_hours: 72,
            default_sync_interval_minutes: 360,
            listen_ip: "0.0.0.0".to_string(),
            lan_ip: "192.168.1.133".to_string(),
            proxy_auth_enabled: false,
            bypass_private_network: false,
            external_api_enabled: true,
            external_api_ip_whitelist: DEFAULT_EXTERNAL_IP_WHITELIST.to_string(),
            external_api_cooldown_base_secs: 60,
            external_api_cooldown_max_secs: 1800,
            external_api_failure_threshold: 1,
            external_api_expose_proxy_credentials: false,
            health_check_interval_minutes: 30,
            health_check_target: "http://cp.cloudflare.com/generate_204".to_string(),
            drop_protection_threshold_pct: 50,
            sub_store_base_url: "http://127.0.0.1:3001".to_string(),
            log_retention_days: 30,
            backup_keep_count: 20,
            system_state: "healthy".to_string(),
            connection_log_enabled: true,
            connection_log_retention_days: 7,
            connection_log_max_rows: 500_000,
            connection_log_sample_interval_ms: 1000,
            connection_log_ignore_internal: true,
        }
    }

    fn make_row(port: u16, name: &str, proto: &str, latency: Option<i64>, healthy: bool) -> RunnableProxyRow {
        RunnableProxyRow {
            port,
            node_id: format!("n_{}", port),
            node_display_name: name.to_string(),
            node_mihomo_name: format!("A01__{}__{}", port, port),
            protocol: proto.to_string(),
            subscription_id: "sub_1".to_string(),
            subscription_short_code: "A01".to_string(),
            subscription_name: "上游源1".to_string(),
            latest_listener_status: Some("listener_up".to_string()),
            latest_proxy_status: if healthy {
                Some("proxy_connectivity_ok".to_string())
            } else {
                None
            },
            latest_latency_ms: latency,
            latest_egress_ip: Some("1.2.3.4".to_string()),
            egress_country_code: None,
            egress_region: None,
            udp_configured: true,
            udp_ok: Some(true),
            udp_checked_at: Some(Utc::now().to_rfc3339()),
            latest_checked_at: Some(Utc::now().to_rfc3339()),
        }
    }

    #[test]
    fn test_region_inference_and_notice_filter() {
        assert_eq!(infer_region("V4-566|香港|x1.5"), Some("HK"));
        assert_eq!(infer_region("【6x】透传专线|美国一🇺🇸"), Some("US"));
        assert_eq!(infer_region("新加坡aw1"), Some("SG"));
        assert_eq!(infer_region("JP-Tokyo-01"), Some("JP"));
        assert_eq!(normalize_region_filter("香港"), "HK");
        assert!(is_notice_node("官网发布页：https://status.example.com"));
        assert!(is_notice_node("剩余流量：100GB"));
        assert!(!is_notice_node("香港aw1"));
        // Notice nodes containing TLD tokens like .us / .uk must not false-match regions
        assert_eq!(infer_region("官网地址：example.us/status.example.pro"), None);
        assert_eq!(infer_region("官网发布页：example.uk"), None);

        // GeoIP takes precedence over name inference and normalizes GB -> UK
        let (cc, name, src) = resolve_node_region("中转线路01", Some("GB"), Some("英国 · 伦敦"));
        assert_eq!(cc.as_deref(), Some("UK"));
        assert_eq!(name.as_deref(), Some("英国 · 伦敦"));
        assert_eq!(src.as_deref(), Some("geoip"));

        // Falls back to display_name when GeoIP not yet probed
        let (cc2, name2, src2) = resolve_node_region("V4-672|日本GPT|x1.5", None, None);
        assert_eq!(cc2.as_deref(), Some("JP"));
        assert_eq!(name2.as_deref(), Some("日本"));
        assert_eq!(src2.as_deref(), Some("name"));
    }

    #[test]
    fn test_pick_strategies_and_cooldown_backoff() {
        let settings = sample_settings();
        let pool = ProxyPoolService::new(&settings);
        let rows = vec![
            make_row(20000, "回家页：https://example.com", "vmess", Some(50), true),
            make_row(20001, "香港01", "vless", Some(120), true),
            make_row(20002, "香港02", "vless", Some(70), true),
            make_row(20003, "美国01", "hysteria2", Some(300), true),
        ];
        let active: HashSet<u16> = [20000, 20001, 20002, 20003].into_iter().collect();
        let lan_peer: IpAddr = "192.168.1.50".parse().unwrap();

        let filter = ProxyFilter {
            airports: vec![],
            protocols: vec![],
            regions: vec!["HK".to_string()],
            keyword: None,
            exclude_keywords: vec![],
            exclude_notice: true,
            healthy_only: true,
            udp_only: false,
            include_cooldown: false,
            max_latency_ms: None,
            exclude_ports: HashSet::new(),
            host_mode: "auto".to_string(),
        };

        // lowest_latency picks 20002 (70ms) and formats LAN IP for LAN caller
        let picked = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "lowest_latency", 1, true, None)
            .unwrap();
        assert_eq!(picked.proxy.port, 20002);
        assert_eq!(picked.proxy.host, "192.168.1.133");
        assert_eq!(picked.proxy.http_proxy, "http://192.168.1.133:20002");

        // Report failure on 20002 -> enters cooldown (60s), next pick chooses 20001
        let (rep, _) = pool.record_failure(20002, &ExtFailureReportReq::default(), lan_peer);
        assert_eq!(rep.pool_status, "cooldown");
        assert_eq!(rep.cooldown_seconds, 60);

        let picked2 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "lowest_latency", 1, true, None)
            .unwrap();
        assert_eq!(picked2.proxy.port, 20001);

        // Second failure doubles cooldown (120s)
        let (rep2, _) = pool.record_failure(20002, &ExtFailureReportReq::default(), lan_peer);
        assert_eq!(rep2.cooldown_seconds, 120);

        // Report success clears cooldown -> 20002 wins again
        let succ = pool.record_success(20002);
        assert!(succ.cleared_cooldown);
        let picked3 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "lowest_latency", 1, true, None)
            .unwrap();
        assert_eq!(picked3.proxy.port, 20002);

        // Sticky strategy consistently picks same port for same session_key
        let s1 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "sticky", 1, true, Some("agent_42"))
            .unwrap();
        let s2 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "sticky", 1, true, Some("agent_42"))
            .unwrap();
        assert_eq!(s1.proxy.port, s2.proxy.port);

        // Round robin alternates across HK ports
        let rr1 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "round_robin", 1, true, None)
            .unwrap();
        let rr2 = pool
            .pick_proxies(&rows, &active, &settings, ("u", "p"), lan_peer, &filter, "round_robin", 1, true, None)
            .unwrap();
        assert_ne!(rr1.proxy.port, rr2.proxy.port);
    }

    #[test]
    fn test_host_resolution_loopback_vs_lan() {
        let settings = sample_settings();
        let (h1, r1) = resolve_host_for_caller(&settings, "127.0.0.1".parse().unwrap(), "auto");
        assert_eq!(h1, "127.0.0.1");
        assert!(r1);

        let (h2, r2) = resolve_host_for_caller(&settings, "192.168.1.50".parse().unwrap(), "auto");
        assert_eq!(h2, "192.168.1.133");
        assert!(r2);

        let mut local_only = settings;
        local_only.listen_ip = "127.0.0.1".to_string();
        let (h3, r3) = resolve_host_for_caller(&local_only, "192.168.1.50".parse().unwrap(), "auto");
        assert_eq!(h3, "127.0.0.1");
        assert!(!r3);
    }
}
