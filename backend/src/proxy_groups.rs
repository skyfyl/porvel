use crate::error::{AppError, AppResult};
use crate::mihomo::builder::GroupBuildSpec;
use crate::models::{GroupFilter, NodeRow, ProxyGroupRow, SystemSettings};
use crate::proxy_pool::{is_notice_node, normalize_region_filter, resolve_node_region};
use regex::Regex;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use url::Url;

pub const DEFAULT_GROUP_TEST_URL: &str = "http://cp.cloudflare.com/generate_204";
pub const PRESET_GROUP_TEST_URLS: &[(&str, &str)] = &[
    ("Cloudflare generate_204 (默认)", "http://cp.cloudflare.com/generate_204"),
    ("Google gstatic generate_204", "https://www.gstatic.com/generate_204"),
];

pub const VALID_GROUP_TYPES: &[&str] = &["url-test", "fallback", "load-balance"];
pub const VALID_LB_STRATEGIES: &[&str] = &[
    "consistent-hashing",
    "round-robin",
    "sticky-sessions",
];

#[derive(Debug, Clone)]
pub struct ResolvedGroupMembers {
    pub member_node_ids: Vec<String>,
    pub member_mihomo_names: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn make_group_mihomo_name(group_id: &str) -> String {
    let short: String = group_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    format!("GRP__{}", short)
}

pub fn effective_test_url(group_test_url: Option<&str>, settings: &SystemSettings) -> String {
    if let Some(u) = group_test_url.map(str::trim).filter(|s| !s.is_empty()) {
        return u.to_string();
    }
    let sys = settings.health_check_target.trim();
    if !sys.is_empty() {
        return sys.to_string();
    }
    DEFAULT_GROUP_TEST_URL.to_string()
}

pub fn normalize_filter(mut filter: GroupFilter) -> GroupFilter {
    filter.regions = filter
        .regions
        .into_iter()
        .map(|r| normalize_region_filter(&r))
        .filter(|r| !r.is_empty())
        .collect();
    filter.subscription_ids = filter
        .subscription_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    filter.protocols = filter
        .protocols
        .into_iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    filter.include_keywords = filter
        .include_keywords
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    filter.exclude_keywords = filter
        .exclude_keywords
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    filter.name_regex = filter
        .name_regex
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    filter
}

fn invalid_param(field: &str, message: impl Into<String>) -> AppError {
    AppError::Api {
        status: axum::http::StatusCode::BAD_REQUEST,
        code: "GROUP_INVALID_PARAM".to_string(),
        message: message.into(),
        details: json!({ "field": field }),
    }
}

pub fn validate_test_url(raw: &str, field: &str) -> AppResult<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 512 {
        return Err(invalid_param(field, "测速 URL 长度不能超过 512 字符"));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| invalid_param(field, "测速 URL 格式无效，需为合法的 http/https 地址"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(invalid_param(field, "测速 URL 仅支持 http 或 https 协议"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid_param(field, "测速 URL 不允许包含用户名或密码（userinfo）"));
    }
    if parsed.host_str().is_none() {
        return Err(invalid_param(field, "测速 URL 缺少主机名"));
    }
    Ok(())
}

pub fn validate_expected_status(raw: &str) -> AppResult<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 64 {
        return Err(invalid_param(
            "expected_status",
            "expected_status 长度不能超过 64 字符",
        ));
    }
    if trimmed == "*" {
        return Ok(());
    }
    for part in trimmed.split('/') {
        let p = part.trim();
        if p.is_empty() {
            return Err(invalid_param(
                "expected_status",
                "expected_status 格式无效，示例: 204、200/204、200-299",
            ));
        }
        if let Some((a, b)) = p.split_once('-') {
            let start: u16 = a.parse().map_err(|_| {
                invalid_param("expected_status", "expected_status 范围起始状态码无效")
            })?;
            let end: u16 = b.parse().map_err(|_| {
                invalid_param("expected_status", "expected_status 范围结束状态码无效")
            })?;
            if !(100..=599).contains(&start) || !(100..=599).contains(&end) || start > end {
                return Err(invalid_param(
                    "expected_status",
                    "expected_status HTTP 状态码范围需在 100-599 且起始 <= 结束",
                ));
            }
        } else {
            let code: u16 = p.parse().map_err(|_| {
                invalid_param(
                    "expected_status",
                    "expected_status 格式无效，示例: 204、200/204、200-299",
                )
            })?;
            if !(100..=599).contains(&code) {
                return Err(invalid_param(
                    "expected_status",
                    "expected_status HTTP 状态码需在 100-599 之间",
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn validate_group_params(
    name: &str,
    group_type: &str,
    filter: &GroupFilter,
    include_node_ids: &[String],
    test_url: Option<&str>,
    expected_status: Option<&str>,
    interval_secs: i64,
    timeout_ms: i64,
    tolerance_ms: i64,
    max_failed_times: i64,
    lb_strategy: Option<&str>,
    port: Option<u16>,
) -> AppResult<()> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() || trimmed_name.chars().count() > 64 {
        return Err(invalid_param("name", "分组名称长度需在 1 到 64 个字符之间"));
    }

    if !VALID_GROUP_TYPES.contains(&group_type) {
        return Err(invalid_param(
            "group_type",
            "调度类型仅支持 url-test、fallback、load-balance",
        ));
    }

    if let Some(re_str) = filter.name_regex.as_deref().filter(|s| !s.trim().is_empty()) {
        if re_str.len() > 256 {
            return Err(invalid_param(
                "filter.name_regex",
                "名称正则表达式长度不能超过 256 字符",
            ));
        }
        Regex::new(re_str).map_err(|e| {
            invalid_param(
                "filter.name_regex",
                format!("名称正则表达式语法无效: {}", e),
            )
        })?;
    }

    let has_filter_condition = filter.match_all
        || filter.udp_only
        || !filter.regions.is_empty()
        || !filter.subscription_ids.is_empty()
        || !filter.protocols.is_empty()
        || !filter.include_keywords.is_empty()
        || !filter.exclude_keywords.is_empty()
        || filter
            .name_regex
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);

    if !has_filter_condition && include_node_ids.is_empty() {
        return Err(invalid_param(
            "filter",
            "请至少配置一项筛选条件（地区/上游源/协议/UDP/关键词/正则/匹配全部）或手动指定节点",
        ));
    }

    if let Some(u) = test_url {
        validate_test_url(u, "test_url")?;
    }
    if let Some(st) = expected_status {
        validate_expected_status(st)?;
    }

    if !(30..=86400).contains(&interval_secs) {
        return Err(invalid_param(
            "interval_secs",
            "测速间隔需在 30 到 86400 秒之间",
        ));
    }
    if !(500..=30000).contains(&timeout_ms) {
        return Err(invalid_param(
            "timeout_ms",
            "测速超时需在 500 到 30000 毫秒之间",
        ));
    }
    if timeout_ms >= interval_secs * 1000 {
        return Err(invalid_param(
            "timeout_ms",
            "测速超时必须小于测速间隔",
        ));
    }
    if !(0..=5000).contains(&tolerance_ms) {
        return Err(invalid_param(
            "tolerance_ms",
            "切换容差需在 0 到 5000 毫秒之间",
        ));
    }
    if !(1..=20).contains(&max_failed_times) {
        return Err(invalid_param(
            "max_failed_times",
            "最大连续失败次数需在 1 到 20 之间",
        ));
    }

    if group_type == "load-balance" {
        if let Some(st) = lb_strategy.filter(|s| !s.trim().is_empty()) {
            if !VALID_LB_STRATEGIES.contains(&st) {
                return Err(invalid_param(
                    "lb_strategy",
                    "负载均衡策略仅支持 consistent-hashing、round-robin、sticky-sessions",
                ));
            }
        }
    }

    if let Some(p) = port {
        if p < 1024 {
            return Err(invalid_param("port", "端口必须在 1024 到 65535 之间"));
        }
    }

    Ok(())
}

/// Resolves group member nodes against the given runnable `(NodeRow, u16)` candidate list.
/// Uses GeoIP-first region resolution (User Decision #3).
pub fn resolve_group_members(
    group_type: &str,
    filter: &GroupFilter,
    include_node_ids: &[String],
    exclude_node_ids: &[String],
    priority_node_ids: &[String],
    runnable: &[(NodeRow, u16)],
    region_hints: &HashMap<String, (Option<String>, Option<String>, Option<bool>)>,
) -> ResolvedGroupMembers {
    let norm_regions: HashSet<String> = filter
        .regions
        .iter()
        .map(|r| normalize_region_filter(r))
        .filter(|r| !r.is_empty())
        .collect();
    let sub_set: HashSet<&str> = filter
        .subscription_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let proto_set: HashSet<String> = filter
        .protocols
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let inc_kws: Vec<String> = filter
        .include_keywords
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let exc_kws: Vec<String> = filter
        .exclude_keywords
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let compiled_regex = filter
        .name_regex
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|pat| Regex::new(pat).ok());

    let has_dynamic_filter = filter.match_all
        || filter.udp_only
        || !norm_regions.is_empty()
        || !sub_set.is_empty()
        || !proto_set.is_empty()
        || !inc_kws.is_empty()
        || !exc_kws.is_empty()
        || compiled_regex.is_some();

    let exclude_set: HashSet<&str> = exclude_node_ids.iter().map(String::as_str).collect();
    let runnable_by_id: HashMap<&str, &NodeRow> = runnable
        .iter()
        .map(|(n, _)| (n.id.as_str(), n))
        .collect();

    let mut matched_ids: HashSet<String> = HashSet::new();

    if has_dynamic_filter {
        for (node, _) in runnable {
            if filter.exclude_notice && is_notice_node(&node.display_name) {
                continue;
            }
            if filter.udp_only {
                let udp_ok = region_hints.get(&node.id).and_then(|(_, _, u)| *u);
                if udp_ok != Some(true) {
                    continue;
                }
            }
            if !norm_regions.is_empty() {
                let (cc, reg) = region_hints
                    .get(&node.id)
                    .map(|(c, r, _)| (c.as_deref(), r.as_deref()))
                    .unwrap_or((None, None));
                let (resolved_code, _, _) = resolve_node_region(&node.display_name, cc, reg);
                let matched_region = match resolved_code.as_deref() {
                    Some(code) => norm_regions.contains(code),
                    None => norm_regions.contains("OTHER") || norm_regions.contains("UNKNOWN"),
                };
                if !matched_region {
                    continue;
                }
            }
            if !sub_set.is_empty() && !sub_set.contains(node.subscription_id.as_str()) {
                continue;
            }
            if !proto_set.is_empty() && !proto_set.contains(&node.protocol.to_lowercase()) {
                continue;
            }
            let lower_name = node.display_name.to_lowercase();
            if !inc_kws.is_empty() && !inc_kws.iter().any(|kw| lower_name.contains(kw)) {
                continue;
            }
            if !exc_kws.is_empty() && exc_kws.iter().any(|kw| lower_name.contains(kw)) {
                continue;
            }
            if let Some(ref re) = compiled_regex {
                if !re.is_match(&node.display_name) {
                    continue;
                }
            }
            matched_ids.insert(node.id.clone());
        }
    }

    let mut warnings = Vec::new();
    for inc_id in include_node_ids {
        if runnable_by_id.contains_key(inc_id.as_str()) {
            matched_ids.insert(inc_id.clone());
        } else {
            warnings.push(format!(
                "强制包含的节点 {} 当前不可运行（已缺失/删除/禁用），已忽略",
                inc_id
            ));
        }
    }

    matched_ids.retain(|id| !exclude_set.contains(id.as_str()));

    let mut members: Vec<&NodeRow> = matched_ids
        .iter()
        .filter_map(|id| runnable_by_id.get(id.as_str()).copied())
        .collect();

    if group_type == "fallback" && !priority_node_ids.is_empty() {
        let priority_rank: HashMap<&str, usize> = priority_node_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| (id.as_str(), idx))
            .collect();
        members.sort_by(|a, b| {
            let ra = priority_rank.get(a.id.as_str()).copied().unwrap_or(usize::MAX);
            let rb = priority_rank.get(b.id.as_str()).copied().unwrap_or(usize::MAX);
            ra.cmp(&rb).then_with(|| a.mihomo_name.cmp(&b.mihomo_name))
        });
    } else {
        members.sort_by(|a, b| a.mihomo_name.cmp(&b.mihomo_name));
    }

    let member_node_ids = members.iter().map(|n| n.id.clone()).collect();
    let member_mihomo_names = members.iter().map(|n| n.mihomo_name.clone()).collect();

    ResolvedGroupMembers {
        member_node_ids,
        member_mihomo_names,
        warnings,
    }
}

/// Builds Mihomo `GroupBuildSpec` list for all enabled groups that have an allocated port.
pub fn build_group_specs(
    groups: &[ProxyGroupRow],
    runnable: &[(NodeRow, u16)],
    region_hints: &HashMap<String, (Option<String>, Option<String>, Option<bool>)>,
    group_ports: &HashMap<String, u16>,
    settings: &SystemSettings,
) -> (Vec<GroupBuildSpec>, HashMap<String, i64>) {
    let mut specs = Vec::new();
    let mut member_counts = HashMap::new();

    for group in groups {
        if !group.enabled || group.deleted_at.is_some() {
            continue;
        }
        let Some(&port) = group_ports.get(&group.id) else {
            tracing::warn!(group_id = %group.id, group_name = %group.name, "Enabled group has no allocated port, skipping");
            continue;
        };
        let filter = group.parsed_filter();
        let include_ids = group.parsed_include_node_ids();
        let exclude_ids = group.parsed_exclude_node_ids();
        let priority_ids = group.parsed_priority_node_ids();

        let resolved = resolve_group_members(
            &group.group_type,
            &filter,
            &include_ids,
            &exclude_ids,
            &priority_ids,
            runnable,
            region_hints,
        );
        member_counts.insert(group.id.clone(), resolved.member_mihomo_names.len() as i64);

        let lb_strategy = if group.group_type == "load-balance" {
            Some(
                group
                    .lb_strategy
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("consistent-hashing")
                    .to_string(),
            )
        } else {
            None
        };

        specs.push(GroupBuildSpec {
            group_id: group.id.clone(),
            display_name: group.name.clone(),
            mihomo_name: group.mihomo_name.clone(),
            group_type: group.group_type.clone(),
            members: resolved.member_mihomo_names,
            test_url: effective_test_url(group.test_url.as_deref(), settings),
            expected_status: group
                .expected_status
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            interval_secs: group.interval_secs.max(30) as u32,
            timeout_ms: group.timeout_ms.max(500) as u32,
            tolerance_ms: if group.group_type == "url-test" {
                Some(group.tolerance_ms.max(0) as u32)
            } else {
                None
            },
            lazy: group.lazy,
            max_failed_times: group.max_failed_times.max(1) as u32,
            lb_strategy,
            listener_port: port,
        });
    }

    (specs, member_counts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn make_node(id: &str, sub_id: &str, display_name: &str, mihomo_name: &str, proto: &str) -> NodeRow {
        let now = Utc::now().to_rfc3339();
        NodeRow {
            id: id.into(),
            subscription_id: sub_id.into(),
            source_node_id: None,
            logical_key: format!("lk_{}", id),
            config_fingerprint: "fp".into(),
            display_name: display_name.into(),
            mihomo_name: mihomo_name.into(),
            protocol: proto.into(),
            server: "1.2.3.4".into(),
            server_port: 443,
            normalized_config: "{}".into(),
            incompatible_reason: None,
            status: "ACTIVE".into(),
            enabled: true,
            first_seen_at: now.clone(),
            last_seen_at: now.clone(),
            missing_since: None,
            deleted_at: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    #[test]
    fn test_resolve_members_geoip_first_and_notice_exclusion() {
        let runnable = vec![
            // Name says US, but GeoIP says HK -> should match HK!
            (make_node("n1", "s1", "US 01", "A01__US01__1", "vless"), 20001),
            // Name says HK, GeoIP says US -> should NOT match HK (GeoIP takes priority)!
            (make_node("n2", "s1", "香港 02", "A01__HK02__2", "vless"), 20002),
            // Name says HK, no GeoIP -> fallback to name -> should match HK!
            (make_node("n3", "s2", "香港 IPLC 03", "A02__HK03__3", "ss"), 20003),
            // Notice node with 香港 in name -> excluded when exclude_notice=true
            (make_node("n4", "s1", "剩余流量: 香港套餐 100GB", "A01__NOTICE__4", "ss"), 20004),
        ];
        let mut hints = HashMap::new();
        hints.insert("n1".to_string(), (Some("HK".to_string()), Some("香港".to_string()), Some(true)));
        hints.insert("n2".to_string(), (Some("US".to_string()), Some("美国".to_string()), Some(false)));

        let filter = GroupFilter {
            regions: vec!["香港".to_string()], // normalized to HK
            exclude_notice: true,
            ..Default::default()
        };

        let res = resolve_group_members("url-test", &filter, &[], &[], &[], &runnable, &hints);
        assert_eq!(res.member_node_ids, vec!["n1".to_string(), "n3".to_string()]);
        assert_eq!(
            res.member_mihomo_names,
            vec!["A01__US01__1".to_string(), "A02__HK03__3".to_string()]
        );

        // udp_only restricts to nodes with verified udp_ok == Some(true)
        let udp_filter = GroupFilter {
            regions: vec!["HK".to_string()],
            udp_only: true,
            exclude_notice: true,
            ..Default::default()
        };
        let res_udp = resolve_group_members("url-test", &udp_filter, &[], &[], &[], &runnable, &hints);
        assert_eq!(res_udp.member_node_ids, vec!["n1".to_string()]);
    }

    #[test]
    fn test_resolve_members_keywords_regex_include_exclude_and_fallback_priority() {
        let runnable = vec![
            (make_node("n1", "s1", "HK-IPLC-01 x1", "A01__HK01__1", "vless"), 20001),
            (make_node("n2", "s1", "HK-BGP-02 x3", "A01__HK02__2", "ss"), 20002),
            (make_node("n3", "s2", "HK-IPLC-03 x1", "A02__HK03__3", "vless"), 20003),
            (make_node("n4", "s2", "SG-01", "A02__SG01__4", "vmess"), 20004),
        ];
        let hints = HashMap::new();
        let filter = GroupFilter {
            regions: vec!["HK".to_string()],
            exclude_keywords: vec!["x3".to_string()],
            name_regex: Some(r"^HK-IPLC-\d+".to_string()),
            exclude_notice: true,
            ..Default::default()
        };

        // Include n4 (SG), exclude n1, prioritize n4 then n3; also include missing n999 -> warning
        let res = resolve_group_members(
            "fallback",
            &filter,
            &["n4".to_string(), "n999".to_string()],
            &["n1".to_string()],
            &["n4".to_string(), "n3".to_string()],
            &runnable,
            &hints,
        );
        assert_eq!(res.member_node_ids, vec!["n4".to_string(), "n3".to_string()]);
        assert_eq!(res.warnings.len(), 1);
    }

    #[test]
    fn test_validate_group_params_rejects_invalid_inputs() {
        let hk_filter = GroupFilter {
            regions: vec!["HK".to_string()],
            ..Default::default()
        };

        // Valid
        assert!(validate_group_params(
            "香港优选",
            "url-test",
            &hk_filter,
            &[],
            Some("http://cp.cloudflare.com/generate_204"),
            Some("204"),
            300,
            5000,
            50,
            3,
            None,
            None,
        )
        .is_ok());

        // Empty filter & empty include_node_ids -> rejected
        assert!(validate_group_params(
            "空规则",
            "url-test",
            &GroupFilter::default(),
            &[],
            None,
            None,
            300,
            5000,
            50,
            3,
            None,
            None,
        )
        .is_err());

        // Userinfo in test_url -> rejected
        assert!(validate_group_params(
            "带凭据URL",
            "url-test",
            &hk_filter,
            &[],
            Some("https://user:pass@cp.cloudflare.com/generate_204"),
            None,
            300,
            5000,
            50,
            3,
            None,
            None,
        )
        .is_err());

        // Invalid regex -> rejected
        let bad_re = GroupFilter {
            name_regex: Some("[unclosed".to_string()),
            ..Default::default()
        };
        assert!(validate_group_params(
            "坏正则",
            "url-test",
            &bad_re,
            &[],
            None,
            None,
            300,
            5000,
            50,
            3,
            None,
            None,
        )
        .is_err());

        // Invalid expected_status -> rejected
        assert!(validate_group_params(
            "坏状态码",
            "url-test",
            &hk_filter,
            &[],
            None,
            Some("999"),
            300,
            5000,
            50,
            3,
            None,
            None,
        )
        .is_err());
    }
}
