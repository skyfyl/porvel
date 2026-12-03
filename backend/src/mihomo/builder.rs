use crate::auth::sha256_hex;
use crate::models::{NodeRow, SystemSettings};
use anyhow::{bail, Result};
use serde_json::{json, Map as JsonMap, Value as JsonValue};
use std::collections::HashSet;

/// Private / local / LAN direct routing rules applied before per-listener `IN-NAME` rules
/// when `settings.bypass_private_network` is enabled.
/// All IP-CIDR / IP-CIDR6 rules use `no-resolve` to avoid local DNS lookups / leaks for public domains.
pub const PRIVATE_NETWORK_DIRECT_RULES: &[&str] = &[
    "DOMAIN,localhost,DIRECT",
    "DOMAIN-SUFFIX,localhost,DIRECT",
    "DOMAIN-SUFFIX,local,DIRECT",
    "DOMAIN-SUFFIX,lan,DIRECT",
    "DOMAIN-SUFFIX,home.arpa,DIRECT",
    "DOMAIN-SUFFIX,internal,DIRECT",
    "IP-CIDR,0.0.0.0/8,DIRECT,no-resolve",
    "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
    "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
    "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve",
    "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
    "IP-CIDR,169.254.0.0/16,DIRECT,no-resolve",
    "IP-CIDR,100.64.0.0/10,DIRECT,no-resolve",
    "IP-CIDR6,::1/128,DIRECT,no-resolve",
    "IP-CIDR6,fc00::/7,DIRECT,no-resolve",
    "IP-CIDR6,fe80::/10,DIRECT,no-resolve",
];

#[derive(Debug, Clone)]
pub struct GroupBuildSpec {
    pub group_id: String,
    pub display_name: String,
    pub mihomo_name: String,
    pub group_type: String, // url-test | fallback | load-balance
    pub members: Vec<String>,
    pub test_url: String,
    pub expected_status: Option<String>,
    pub interval_secs: u32,
    pub timeout_ms: u32,
    pub tolerance_ms: Option<u32>,
    pub lazy: bool,
    pub max_failed_times: u32,
    pub lb_strategy: Option<String>,
    pub listener_port: u16,
}

#[derive(Debug, Clone)]
pub struct BuiltMihomoConfig {
    pub yaml_content: String,
    pub config_hash: String,
    pub node_count: usize,
    pub group_count: usize,
    pub empty_group_names: Vec<String>,
    pub listener_count: usize,
    pub listener_ports: Vec<u16>,
}

/// Builds a complete, validated Mihomo YAML configuration for all active, enabled, compatible nodes.
pub fn build_mihomo_config(
    nodes_with_ports: &[(NodeRow, u16)],
    settings: &SystemSettings,
    controller_port: u16,
    controller_secret: &str,
    proxy_username: &str,
    proxy_password: &str,
) -> Result<BuiltMihomoConfig> {
    build_mihomo_config_with_groups(
        nodes_with_ports,
        &[],
        settings,
        controller_port,
        controller_secret,
        proxy_username,
        proxy_password,
    )
}

/// Builds a complete, validated Mihomo YAML configuration including optional proxy-groups and group listeners.
/// When `groups` is empty, `proxy-groups` is omitted so the generated YAML and hash remain identical to node-only builds.
pub fn build_mihomo_config_with_groups(
    nodes_with_ports: &[(NodeRow, u16)],
    groups: &[GroupBuildSpec],
    settings: &SystemSettings,
    controller_port: u16,
    controller_secret: &str,
    proxy_username: &str,
    proxy_password: &str,
) -> Result<BuiltMihomoConfig> {
    let mut seen_proxy_names: HashSet<String> = HashSet::new();
    let mut seen_group_names: HashSet<String> = HashSet::new();
    let mut seen_ports: HashSet<u16> = HashSet::new();
    let mut proxies: Vec<JsonValue> = Vec::with_capacity(nodes_with_ports.len());
    let mut proxy_groups: Vec<JsonValue> = Vec::with_capacity(groups.len());
    let mut empty_group_names: Vec<String> = Vec::new();
    let mut listeners: Vec<JsonValue> = Vec::with_capacity(nodes_with_ports.len() + groups.len());
    let mut listener_ports: Vec<u16> = Vec::with_capacity(nodes_with_ports.len() + groups.len());
    let mut listener_bindings: Vec<(String, String)> =
        Vec::with_capacity(nodes_with_ports.len() + groups.len());

    for (node, port) in nodes_with_ports {
        if !seen_proxy_names.insert(node.mihomo_name.clone()) {
            bail!("重复的 Mihomo proxy 名称: {}", node.mihomo_name);
        }
        if !seen_ports.insert(*port) {
            bail!("重复的 Mixed Listener 端口: {}", port);
        }

        let mut proxy_obj: JsonMap<String, JsonValue> =
            serde_json::from_str(&node.normalized_config)
                .map_err(|e| anyhow::anyhow!("节点 {} 配置 JSON 解析失败: {}", node.id, e))?;
        proxy_obj.insert("name".to_string(), JsonValue::String(node.mihomo_name.clone()));
        proxies.push(JsonValue::Object(proxy_obj));

        let listener_name = format!("listener_{}", port);
        let mut listener_obj = json!({
            "name": listener_name,
            "type": "mixed",
            "listen": settings.listen_ip,
            "port": port
        });
        if !settings.bypass_private_network {
            listener_obj["proxy"] = json!(node.mihomo_name);
        }
        if settings.proxy_auth_enabled {
            listener_obj["users"] = json!([
                {
                    "username": proxy_username,
                    "password": proxy_password
                }
            ]);
        }
        listeners.push(listener_obj);
        listener_ports.push(*port);
        listener_bindings.push((listener_name, node.mihomo_name.clone()));
    }

    for grp in groups {
        if seen_proxy_names.contains(&grp.mihomo_name)
            || !seen_group_names.insert(grp.mihomo_name.clone())
        {
            bail!("分组内部名称冲突: {}", grp.mihomo_name);
        }
        if !seen_ports.insert(grp.listener_port) {
            bail!("分组端口与已有监听端口冲突: {}", grp.listener_port);
        }

        let group_proxies: Vec<String> = if grp.members.is_empty() {
            empty_group_names.push(grp.mihomo_name.clone());
            vec!["REJECT".to_string()]
        } else {
            for m in &grp.members {
                if !seen_proxy_names.contains(m) {
                    bail!("分组 {} 引用了不存在的成员节点: {}", grp.mihomo_name, m);
                }
            }
            grp.members.clone()
        };

        let mut group_obj = JsonMap::new();
        group_obj.insert("name".to_string(), json!(grp.mihomo_name));
        group_obj.insert("type".to_string(), json!(grp.group_type));
        group_obj.insert("proxies".to_string(), json!(group_proxies));
        group_obj.insert("url".to_string(), json!(grp.test_url));
        if let Some(ref st) = grp.expected_status {
            if !st.trim().is_empty() {
                group_obj.insert("expected-status".to_string(), json!(st.trim()));
            }
        }
        group_obj.insert("interval".to_string(), json!(grp.interval_secs));
        group_obj.insert("timeout".to_string(), json!(grp.timeout_ms));
        group_obj.insert("lazy".to_string(), json!(grp.lazy));
        group_obj.insert("max-failed-times".to_string(), json!(grp.max_failed_times));

        if grp.group_type == "url-test" {
            if let Some(tol) = grp.tolerance_ms {
                group_obj.insert("tolerance".to_string(), json!(tol));
            }
        } else if grp.group_type == "load-balance" {
            let strategy = grp
                .lb_strategy
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("consistent-hashing");
            group_obj.insert("strategy".to_string(), json!(strategy));
        }

        proxy_groups.push(JsonValue::Object(group_obj));

        let listener_name = format!("listener_{}", grp.listener_port);
        let mut listener_obj = json!({
            "name": listener_name,
            "type": "mixed",
            "listen": settings.listen_ip,
            "port": grp.listener_port
        });
        if !settings.bypass_private_network {
            listener_obj["proxy"] = json!(grp.mihomo_name);
        }
        if settings.proxy_auth_enabled {
            listener_obj["users"] = json!([
                {
                    "username": proxy_username,
                    "password": proxy_password
                }
            ]);
        }
        listeners.push(listener_obj);
        listener_ports.push(grp.listener_port);
        listener_bindings.push((listener_name, grp.mihomo_name.clone()));
    }

    // Verify every listener explicitly binds to a defined proxy or proxy-group
    for (listener_name, bound) in &listener_bindings {
        if !seen_proxy_names.contains(bound) && !seen_group_names.contains(bound) {
            bail!("Listener {} 绑定了不存在的 proxy/group: {}", listener_name, bound);
        }
        if settings.bypass_private_network && bound.contains(',') {
            bail!(
                "Listener {} 目标名称包含非法逗号，无法生成 IN-NAME 规则: {}",
                listener_name,
                bound
            );
        }
    }
    if !settings.bypass_private_network {
        for l in &listeners {
            let bound = l
                .get("proxy")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Listener 缺少 proxy 绑定"))?;
            if !seen_proxy_names.contains(bound) && !seen_group_names.contains(bound) {
                bail!("Listener 绑定了不存在的 proxy/group: {}", bound);
            }
        }
    }

    let rules: Vec<String> = if settings.bypass_private_network {
        let mut r = Vec::with_capacity(
            PRIVATE_NETWORK_DIRECT_RULES.len() + listener_bindings.len() + 1,
        );
        for rule in PRIVATE_NETWORK_DIRECT_RULES {
            r.push((*rule).to_string());
        }
        for (listener_name, target) in &listener_bindings {
            r.push(format!("IN-NAME,{},{}", listener_name, target));
        }
        r.push("MATCH,REJECT".to_string());
        r
    } else {
        vec!["MATCH,DIRECT".to_string()]
    };

    let mut root_map = JsonMap::new();
    root_map.insert("mode".to_string(), json!("rule"));
    root_map.insert("log-level".to_string(), json!("warning"));
    root_map.insert("allow-lan".to_string(), json!(true));
    root_map.insert(
        "external-controller".to_string(),
        json!(format!("127.0.0.1:{}", controller_port)),
    );
    root_map.insert("secret".to_string(), json!(controller_secret));
    root_map.insert("unified-delay".to_string(), json!(true));
    root_map.insert("tcp-concurrent".to_string(), json!(true));
    root_map.insert("find-process-mode".to_string(), json!("off"));
    root_map.insert("proxies".to_string(), json!(proxies));
    if !proxy_groups.is_empty() {
        root_map.insert("proxy-groups".to_string(), json!(proxy_groups));
    }
    root_map.insert("listeners".to_string(), json!(listeners));
    root_map.insert("rules".to_string(), json!(rules));

    let root = JsonValue::Object(root_map);
    let yaml_content = serde_yaml::to_string(&root)?;
    let config_hash = sha256_hex(yaml_content.as_bytes());

    Ok(BuiltMihomoConfig {
        yaml_content,
        config_hash,
        node_count: proxies.len(),
        group_count: proxy_groups.len(),
        empty_group_names,
        listener_count: listeners.len(),
        listener_ports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_settings() -> SystemSettings {
        SystemSettings {
            port_pool_start: 20000,
            port_pool_end: 29999,
            group_port_pool_start: 30000,
            group_port_pool_end: 30999,
            delete_grace_hours: 72,
            default_sync_interval_minutes: 360,
            listen_ip: "127.0.0.1".to_string(),
            lan_ip: "192.168.1.10".to_string(),
            proxy_auth_enabled: true,
            bypass_private_network: false,
            external_api_enabled: true,
            external_api_ip_whitelist: crate::net_acl::DEFAULT_EXTERNAL_IP_WHITELIST.to_string(),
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

    fn make_node(id: &str, mihomo_name: &str) -> NodeRow {
        let now = Utc::now().to_rfc3339();
        NodeRow {
            id: id.into(),
            subscription_id: "sub1".into(),
            source_node_id: None,
            logical_key: format!("lk_{}", id),
            config_fingerprint: "fp".into(),
            display_name: "HK 01".into(),
            mihomo_name: mihomo_name.into(),
            protocol: "ss".into(),
            server: "1.2.3.4".into(),
            server_port: 443,
            normalized_config: r#"{"type":"ss","server":"1.2.3.4","port":443,"cipher":"aes-128-gcm","password":"pw"}"#.into(),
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
    fn test_builder_generates_unique_listeners_with_auth_and_binding() {
        let nodes = vec![
            (make_node("1", "A01__HK01__1"), 20001),
            (make_node("2", "A02__HK01__2"), 20002),
        ];
        let built = build_mihomo_config(&nodes, &sample_settings(), 19090, "sec", "user1", "pass1").unwrap();
        assert_eq!(built.node_count, 2);
        assert_eq!(built.listener_count, 2);
        let parsed: serde_yaml::Value = serde_yaml::from_str(&built.yaml_content).unwrap();
        let listeners = parsed["listeners"].as_sequence().unwrap();
        assert_eq!(listeners.len(), 2);
        assert_eq!(listeners[0]["proxy"].as_str().unwrap(), "A01__HK01__1");
        assert_eq!(listeners[1]["proxy"].as_str().unwrap(), "A02__HK01__2");
        assert_eq!(listeners[0]["users"][0]["username"].as_str().unwrap(), "user1");
    }

    #[test]
    fn test_builder_omits_users_when_proxy_auth_disabled() {
        let mut settings = sample_settings();
        settings.proxy_auth_enabled = false;
        let nodes = vec![(make_node("1", "A01__HK01__1"), 20001)];
        let built = build_mihomo_config(&nodes, &settings, 19090, "sec", "user1", "pass1").unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&built.yaml_content).unwrap();
        let listeners = parsed["listeners"].as_sequence().unwrap();
        assert_eq!(listeners.len(), 1);
        assert!(listeners[0].get("users").is_none());
    }

    #[test]
    fn test_builder_rejects_duplicate_proxy_name() {
        let nodes = vec![
            (make_node("1", "DUP"), 20001),
            (make_node("2", "DUP"), 20002),
        ];
        let res = build_mihomo_config(&nodes, &sample_settings(), 19090, "sec", "u", "p");
        assert!(res.is_err());
    }

    #[test]
    fn test_builder_with_groups_and_empty_group_reject() {
        let nodes = vec![
            (make_node("1", "A01__HK01__1"), 20001),
            (make_node("2", "A02__HK02__2"), 20002),
        ];
        let settings = sample_settings();

        // 0 groups omits proxy-groups key and matches node-only hash
        let no_grp = build_mihomo_config(&nodes, &settings, 19090, "sec", "u", "p").unwrap();
        let no_grp2 =
            build_mihomo_config_with_groups(&nodes, &[], &settings, 19090, "sec", "u", "p").unwrap();
        assert_eq!(no_grp.config_hash, no_grp2.config_hash);
        let parsed_no_grp: serde_yaml::Value = serde_yaml::from_str(&no_grp.yaml_content).unwrap();
        assert!(parsed_no_grp.get("proxy-groups").is_none());

        // With url-test, load-balance, and an empty fallback group
        let groups = vec![
            GroupBuildSpec {
                group_id: "g1".into(),
                display_name: "香港优选".into(),
                mihomo_name: "GRP__11111111".into(),
                group_type: "url-test".into(),
                members: vec!["A01__HK01__1".into(), "A02__HK02__2".into()],
                test_url: "http://cp.cloudflare.com/generate_204".into(),
                expected_status: Some("204".into()),
                interval_secs: 300,
                timeout_ms: 5000,
                tolerance_ms: Some(50),
                lazy: false,
                max_failed_times: 3,
                lb_strategy: None,
                listener_port: 30000,
            },
            GroupBuildSpec {
                group_id: "g2".into(),
                display_name: "空组".into(),
                mihomo_name: "GRP__22222222".into(),
                group_type: "fallback".into(),
                members: vec![],
                test_url: "http://cp.cloudflare.com/generate_204".into(),
                expected_status: None,
                interval_secs: 300,
                timeout_ms: 5000,
                tolerance_ms: None,
                lazy: false,
                max_failed_times: 3,
                lb_strategy: None,
                listener_port: 30001,
            },
            GroupBuildSpec {
                group_id: "g3".into(),
                display_name: "均衡组".into(),
                mihomo_name: "GRP__33333333".into(),
                group_type: "load-balance".into(),
                members: vec!["A01__HK01__1".into()],
                test_url: "http://cp.cloudflare.com/generate_204".into(),
                expected_status: None,
                interval_secs: 300,
                timeout_ms: 5000,
                tolerance_ms: None,
                lazy: false,
                max_failed_times: 3,
                lb_strategy: Some("sticky-sessions".into()),
                listener_port: 30002,
            },
        ];

        let built =
            build_mihomo_config_with_groups(&nodes, &groups, &settings, 19090, "sec", "u", "p")
                .unwrap();
        assert_eq!(built.node_count, 2);
        assert_eq!(built.group_count, 3);
        assert_eq!(built.listener_count, 5);
        assert_eq!(built.empty_group_names, vec!["GRP__22222222".to_string()]);

        let parsed: serde_yaml::Value = serde_yaml::from_str(&built.yaml_content).unwrap();
        let pgs = parsed["proxy-groups"].as_sequence().unwrap();
        assert_eq!(pgs.len(), 3);
        assert_eq!(pgs[0]["tolerance"].as_u64(), Some(50));
        assert_eq!(pgs[1]["proxies"][0].as_str(), Some("REJECT"));
        assert_eq!(pgs[2]["strategy"].as_str(), Some("sticky-sessions"));
    }

    #[test]
    fn test_builder_bypass_private_network_uses_direct_and_in_name_rules() {
        let nodes = vec![
            (make_node("1", "A01__HK01__1"), 20001),
            (make_node("2", "A02__HK02__2"), 20002),
        ];
        let groups = vec![GroupBuildSpec {
            group_id: "g1".into(),
            display_name: "香港优选".into(),
            mihomo_name: "GRP__11111111".into(),
            group_type: "url-test".into(),
            members: vec!["A01__HK01__1".into(), "A02__HK02__2".into()],
            test_url: "http://cp.cloudflare.com/generate_204".into(),
            expected_status: Some("204".into()),
            interval_secs: 300,
            timeout_ms: 5000,
            tolerance_ms: Some(50),
            lazy: false,
            max_failed_times: 3,
            lb_strategy: None,
            listener_port: 30000,
        }];
        let mut settings = sample_settings();
        settings.bypass_private_network = true;

        let built =
            build_mihomo_config_with_groups(&nodes, &groups, &settings, 19090, "sec", "u", "p")
                .unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&built.yaml_content).unwrap();

        let listeners = parsed["listeners"].as_sequence().unwrap();
        assert_eq!(listeners.len(), 3);
        for l in listeners {
            assert!(
                l.get("proxy").is_none(),
                "bypass_private_network=true 时 listener 不应硬绑定 proxy"
            );
        }

        let rules: Vec<&str> = parsed["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(rules.contains(&"DOMAIN,localhost,DIRECT"));
        assert!(rules.contains(&"IP-CIDR,127.0.0.0/8,DIRECT,no-resolve"));
        assert!(rules.contains(&"IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"));
        assert!(rules.contains(&"IP-CIDR6,::1/128,DIRECT,no-resolve"));
        assert!(rules.contains(&"IN-NAME,listener_20001,A01__HK01__1"));
        assert!(rules.contains(&"IN-NAME,listener_20002,A02__HK02__2"));
        assert!(rules.contains(&"IN-NAME,listener_30000,GRP__11111111"));
        assert_eq!(rules.last().copied(), Some("MATCH,REJECT"));

        // Ensure all private direct rules appear BEFORE any IN-NAME rule
        let first_in_name = rules
            .iter()
            .position(|r| r.starts_with("IN-NAME,"))
            .unwrap();
        assert_eq!(first_in_name, PRIVATE_NETWORK_DIRECT_RULES.len());
    }
}
