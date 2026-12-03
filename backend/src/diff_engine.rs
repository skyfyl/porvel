use crate::models::NodeRow;
use crate::normalizer::{sanitize_mihomo_segment, NormalizedNode};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct DiffSummary {
    pub source_node_count: usize,
    pub added: usize,
    pub unchanged: usize,
    pub renamed: usize,
    pub modified: usize,
    pub missing: usize,
    pub recovered: usize,
    pub deleted: usize,
    pub incompatible: usize,
    pub ambiguous: usize,
    pub sample_changes: Vec<String>,
}

impl DiffSummary {
    fn push_sample(&mut self, msg: String) {
        if self.sample_changes.len() < 40 {
            self.sample_changes.push(msg);
        }
    }
}

#[derive(Debug, Clone)]
pub enum DiffAction {
    Add {
        new_id: String,
        logical_key: String,
        mihomo_name: String,
        node: NormalizedNode,
        status: String, // ACTIVE | INCOMPATIBLE | IDENTITY_AMBIGUOUS
    },
    Unchanged {
        existing_id: String,
        existing_status: String,
        node: NormalizedNode,
    },
    Renamed {
        existing_id: String,
        existing_status: String,
        old_name: String,
        node: NormalizedNode,
    },
    Modified {
        existing_id: String,
        old_fingerprint: String,
        old_name: String,
        node: NormalizedNode,
        new_status: String, // ACTIVE | INCOMPATIBLE
    },
    Recovered {
        existing_id: String,
        old_name: String,
        old_fingerprint: String,
        node: NormalizedNode,
        new_status: String,
    },
    MarkMissing {
        existing_id: String,
        old_status: String,
    },
    MarkDeleted {
        existing_id: String,
        old_status: String,
    },
}

#[derive(Debug, Clone)]
pub struct DiffPlan {
    pub actions: Vec<DiffAction>,
    pub summary: DiffSummary,
}

#[derive(Debug, Clone)]
pub enum DiffProtectionError {
    EmptyResult { existing_active: usize },
    SuddenDrop {
        existing_active: usize,
        incoming_count: usize,
        drop_pct: i64,
        threshold_pct: i64,
    },
}

pub fn compute_subscription_diff(
    sub_short_code: &str,
    existing_nodes: &[NodeRow],
    incoming_nodes: &[NormalizedNode],
    delete_grace_hours: i64,
    drop_protection_threshold_pct: i64,
    force_apply: bool,
    now: DateTime<Utc>,
) -> Result<DiffPlan, DiffProtectionError> {
    // Only consider non-deleted existing nodes for matching; deleted nodes are historical
    let active_existing_count = existing_nodes
        .iter()
        .filter(|n| n.status == "ACTIVE")
        .count();

    if active_existing_count > 0 && incoming_nodes.is_empty() && !force_apply {
        return Err(DiffProtectionError::EmptyResult {
            existing_active: active_existing_count,
        });
    }

    if active_existing_count >= 5 && !force_apply && drop_protection_threshold_pct > 0 {
        let incoming_len = incoming_nodes.len();
        if incoming_len < active_existing_count {
            let dropped = active_existing_count - incoming_len;
            let drop_pct = ((dropped as f64 / active_existing_count as f64) * 100.0).round() as i64;
            if drop_pct > drop_protection_threshold_pct {
                return Err(DiffProtectionError::SuddenDrop {
                    existing_active: active_existing_count,
                    incoming_count: incoming_len,
                    drop_pct,
                    threshold_pct: drop_protection_threshold_pct,
                });
            }
        }
    }

    let candidate_existing: Vec<&NodeRow> = existing_nodes
        .iter()
        .filter(|n| n.status != "DELETED")
        .collect();

    let mut matched_existing: HashSet<usize> = HashSet::new();
    let mut matched_incoming: HashSet<usize> = HashSet::new();
    let mut actions: Vec<DiffAction> = Vec::new();
    let mut summary = DiffSummary {
        source_node_count: incoming_nodes.len(),
        added: 0,
        unchanged: 0,
        renamed: 0,
        modified: 0,
        missing: 0,
        recovered: 0,
        deleted: 0,
        incompatible: 0,
        ambiguous: 0,
        sample_changes: Vec::new(),
    };

    // Helper closure to record match between existing[e_idx] and incoming[i_idx]
    let record_match = |e_node: &NodeRow,
                        i_node: &NormalizedNode,
                        actions: &mut Vec<DiffAction>,
                        summary: &mut DiffSummary| {
        let target_status = if i_node.compatible {
            "ACTIVE"
        } else {
            summary.incompatible += 1;
            "INCOMPATIBLE"
        };

        if e_node.status == "MISSING" {
            summary.recovered += 1;
            summary.push_sample(format!("恢复节点: {}", i_node.display_name));
            actions.push(DiffAction::Recovered {
                existing_id: e_node.id.clone(),
                old_name: e_node.display_name.clone(),
                old_fingerprint: e_node.config_fingerprint.clone(),
                node: i_node.clone(),
                new_status: target_status.to_string(),
            });
            return;
        }

        // If config_fingerprint is unchanged, preserve INCOMPATIBLE (including mihomo -t isolated nodes)
        // and IDENTITY_AMBIGUOUS (awaiting manual admin resolution) instead of silently re-activating them.
        if e_node.config_fingerprint == i_node.config_fingerprint
            && (e_node.status == target_status
                || e_node.status == "INCOMPATIBLE"
                || e_node.status == "IDENTITY_AMBIGUOUS")
        {
            if e_node.status == "INCOMPATIBLE" && target_status != "INCOMPATIBLE" {
                summary.incompatible += 1;
            }
            if e_node.status == "IDENTITY_AMBIGUOUS" {
                summary.ambiguous += 1;
            }
            if e_node.display_name != i_node.display_name {
                summary.renamed += 1;
                summary.push_sample(format!(
                    "改名节点: {} -> {}",
                    e_node.display_name, i_node.display_name
                ));
                actions.push(DiffAction::Renamed {
                    existing_id: e_node.id.clone(),
                    existing_status: e_node.status.clone(),
                    old_name: e_node.display_name.clone(),
                    node: i_node.clone(),
                });
            } else {
                summary.unchanged += 1;
                actions.push(DiffAction::Unchanged {
                    existing_id: e_node.id.clone(),
                    existing_status: e_node.status.clone(),
                    node: i_node.clone(),
                });
            }
        } else {
            summary.modified += 1;
            summary.push_sample(format!("配置更新: {}", i_node.display_name));
            actions.push(DiffAction::Modified {
                existing_id: e_node.id.clone(),
                old_fingerprint: e_node.config_fingerprint.clone(),
                old_name: e_node.display_name.clone(),
                node: i_node.clone(),
                new_status: target_status.to_string(),
            });
        }
    };

    // Pass 1: Match by stable source_node_id (if provided)
    {
        let mut by_src: HashMap<&str, Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if let Some(sid) = e.source_node_id.as_deref() {
                by_src.entry(sid).or_default().push(ei);
            }
        }
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if let Some(sid) = inc.source_node_id.as_deref() {
                if let Some(e_list) = by_src.get(sid) {
                    let avail: Vec<usize> = e_list
                        .iter()
                        .copied()
                        .filter(|ei| !matched_existing.contains(ei))
                        .collect();
                    if avail.len() == 1 {
                        let ei = avail[0];
                        matched_existing.insert(ei);
                        matched_incoming.insert(ii);
                        record_match(
                            candidate_existing[ei],
                            inc,
                            &mut actions,
                            &mut summary,
                        );
                    }
                }
            }
        }
    }

    // Pass 2: Exact config_fingerprint + display_name match (unchanged / recovered)
    {
        let mut by_fp_name: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if matched_existing.contains(&ei) {
                continue;
            }
            by_fp_name
                .entry((e.config_fingerprint.as_str(), e.display_name.as_str()))
                .or_default()
                .push(ei);
        }
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if matched_incoming.contains(&ii) {
                continue;
            }
            if let Some(e_list) =
                by_fp_name.get(&(inc.config_fingerprint.as_str(), inc.display_name.as_str()))
            {
                if let Some(&ei) = e_list.iter().find(|ei| !matched_existing.contains(ei)) {
                    matched_existing.insert(ei);
                    matched_incoming.insert(ii);
                    record_match(
                        candidate_existing[ei],
                        inc,
                        &mut actions,
                        &mut summary,
                    );
                }
            }
        }
    }

    // Pass 3: Exact config_fingerprint match only (handles pure renames!)
    {
        let mut by_fp: HashMap<&str, Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if matched_existing.contains(&ei) {
                continue;
            }
            by_fp.entry(e.config_fingerprint.as_str()).or_default().push(ei);
        }
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if matched_incoming.contains(&ii) {
                continue;
            }
            if let Some(e_list) = by_fp.get(inc.config_fingerprint.as_str()) {
                let avail: Vec<usize> = e_list
                    .iter()
                    .copied()
                    .filter(|ei| !matched_existing.contains(ei))
                    .collect();
                if !avail.is_empty() {
                    let ei = avail[0];
                    matched_existing.insert(ei);
                    matched_incoming.insert(ii);
                    record_match(
                        candidate_existing[ei],
                        inc,
                        &mut actions,
                        &mut summary,
                    );
                }
            }
        }
    }

    // Pass 4: Match by (protocol, server, server_port, display_name) for confident config updates
    {
        let mut ex_by_key: HashMap<(String, String, i64, String), Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if matched_existing.contains(&ei) {
                continue;
            }
            ex_by_key
                .entry((
                    e.protocol.clone(),
                    e.server.clone(),
                    e.server_port,
                    e.display_name.clone(),
                ))
                .or_default()
                .push(ei);
        }
        let mut inc_by_key: HashMap<(String, String, i64, String), Vec<usize>> = HashMap::new();
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if matched_incoming.contains(&ii) {
                continue;
            }
            inc_by_key
                .entry((
                    inc.protocol.clone(),
                    inc.server.clone(),
                    inc.server_port,
                    inc.display_name.clone(),
                ))
                .or_default()
                .push(ii);
        }

        for (key, inc_indices) in &inc_by_key {
            if let Some(ex_indices) = ex_by_key.get(key) {
                if ex_indices.len() == 1 && inc_indices.len() == 1 {
                    let ei = ex_indices[0];
                    let ii = inc_indices[0];
                    matched_existing.insert(ei);
                    matched_incoming.insert(ii);
                    record_match(
                        candidate_existing[ei],
                        &incoming_nodes[ii],
                        &mut actions,
                        &mut summary,
                    );
                }
            }
        }
    }

    // Pass 4b: Match by (protocol, server, display_name) when strictly 1-to-1 unique
    // Handles remote port rotation / Hysteria2 port-hopping without creating duplicate local ports!
    {
        let mut ex_by_psd: HashMap<(String, String, String), Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if matched_existing.contains(&ei) {
                continue;
            }
            ex_by_psd
                .entry((e.protocol.clone(), e.server.clone(), e.display_name.clone()))
                .or_default()
                .push(ei);
        }
        let mut inc_by_psd: HashMap<(String, String, String), Vec<usize>> = HashMap::new();
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if matched_incoming.contains(&ii) {
                continue;
            }
            inc_by_psd
                .entry((inc.protocol.clone(), inc.server.clone(), inc.display_name.clone()))
                .or_default()
                .push(ii);
        }

        for (key, inc_indices) in &inc_by_psd {
            if let Some(ex_indices) = ex_by_psd.get(key) {
                if ex_indices.len() == 1 && inc_indices.len() == 1 {
                    let ei = ex_indices[0];
                    let ii = inc_indices[0];
                    matched_existing.insert(ei);
                    matched_incoming.insert(ii);
                    record_match(
                        candidate_existing[ei],
                        &incoming_nodes[ii],
                        &mut actions,
                        &mut summary,
                    );
                }
            }
        }
    }

    // Pass 5: Match by (protocol, server, server_port) ONLY when 1-to-1 unambiguous;
    // if multiple candidates share same (protocol, server, server_port), mark incoming as IDENTITY_AMBIGUOUS
    let mut ambiguous_incoming: HashSet<usize> = HashSet::new();
    {
        let mut ex_by_ep: HashMap<(String, String, i64), Vec<usize>> = HashMap::new();
        for (ei, e) in candidate_existing.iter().enumerate() {
            if matched_existing.contains(&ei) {
                continue;
            }
            ex_by_ep
                .entry((e.protocol.clone(), e.server.clone(), e.server_port))
                .or_default()
                .push(ei);
        }
        let mut inc_by_ep: HashMap<(String, String, i64), Vec<usize>> = HashMap::new();
        for (ii, inc) in incoming_nodes.iter().enumerate() {
            if matched_incoming.contains(&ii) {
                continue;
            }
            inc_by_ep
                .entry((inc.protocol.clone(), inc.server.clone(), inc.server_port))
                .or_default()
                .push(ii);
        }

        for (ep, inc_indices) in &inc_by_ep {
            if let Some(ex_indices) = ex_by_ep.get(ep) {
                if ex_indices.len() == 1 && inc_indices.len() == 1 {
                    let ei = ex_indices[0];
                    let ii = inc_indices[0];
                    matched_existing.insert(ei);
                    matched_incoming.insert(ii);
                    record_match(
                        candidate_existing[ei],
                        &incoming_nodes[ii],
                        &mut actions,
                        &mut summary,
                    );
                } else {
                    // Identity is ambiguous! Do not guess-merge over existing nodes.
                    for &ii in inc_indices {
                        ambiguous_incoming.insert(ii);
                    }
                }
            }
        }
    }

    // Pass 6: Remaining incoming nodes -> ADD (or IDENTITY_AMBIGUOUS / INCOMPATIBLE)
    let mut used_logical_keys: HashSet<String> = existing_nodes
        .iter()
        .map(|n| n.logical_key.clone())
        .collect();

    for (ii, inc) in incoming_nodes.iter().enumerate() {
        if matched_incoming.contains(&ii) {
            continue;
        }
        let new_id = Uuid::new_v4().to_string();
        let short_id = &new_id[..8];
        let base_lk = inc
            .source_node_id
            .clone()
            .unwrap_or_else(|| format!("{}:{}:{}:{}", inc.protocol, inc.server, inc.server_port, &inc.config_fingerprint[..12]));
        let logical_key = if used_logical_keys.contains(&base_lk) {
            format!("{}#{}", base_lk, short_id)
        } else {
            base_lk
        };
        used_logical_keys.insert(logical_key.clone());

        let mihomo_name = format!(
            "{}__{}__{}",
            sub_short_code,
            sanitize_mihomo_segment(&inc.display_name),
            short_id
        );

        let status = if !inc.compatible {
            summary.incompatible += 1;
            summary.push_sample(format!("不兼容节点: {}", inc.display_name));
            "INCOMPATIBLE".to_string()
        } else if ambiguous_incoming.contains(&ii) {
            summary.ambiguous += 1;
            summary.push_sample(format!("身份歧义节点(待确认): {}", inc.display_name));
            "IDENTITY_AMBIGUOUS".to_string()
        } else {
            summary.added += 1;
            summary.push_sample(format!("新增节点: {}", inc.display_name));
            "ACTIVE".to_string()
        };

        actions.push(DiffAction::Add {
            new_id,
            logical_key,
            mihomo_name,
            node: inc.clone(),
            status,
        });
    }

    // Pass 7: Unmatched existing nodes -> MISSING or DELETED (if grace expired)
    let grace_dur = Duration::hours(delete_grace_hours.max(0));
    for (ei, e) in candidate_existing.iter().enumerate() {
        if matched_existing.contains(&ei) {
            continue;
        }
        if e.status == "MISSING" {
            let expired = e
                .missing_since
                .as_deref()
                .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
                .map(|dt| now.signed_duration_since(dt.with_timezone(&Utc)) >= grace_dur)
                .unwrap_or(false);
            if expired {
                summary.deleted += 1;
                summary.push_sample(format!("超宽限期删除: {}", e.display_name));
                actions.push(DiffAction::MarkDeleted {
                    existing_id: e.id.clone(),
                    old_status: e.status.clone(),
                });
            }
        } else {
            summary.missing += 1;
            summary.push_sample(format!("暂时缺失: {}", e.display_name));
            actions.push(DiffAction::MarkMissing {
                existing_id: e.id.clone(),
                old_status: e.status.clone(),
            });
        }
    }

    Ok(DiffPlan { actions, summary })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalizer::parse_mihomo_yaml_proxies;

    fn make_existing(
        id: &str,
        sub_id: &str,
        node: &NormalizedNode,
        status: &str,
        missing_since: Option<String>,
    ) -> NodeRow {
        let now = Utc::now().to_rfc3339();
        NodeRow {
            id: id.to_string(),
            subscription_id: sub_id.to_string(),
            source_node_id: node.source_node_id.clone(),
            logical_key: format!("lk_{}", id),
            config_fingerprint: node.config_fingerprint.clone(),
            display_name: node.display_name.clone(),
            mihomo_name: format!("A01__{}__{}", node.display_name, id),
            protocol: node.protocol.clone(),
            server: node.server.clone(),
            server_port: node.server_port,
            normalized_config: node.normalized_config_json.clone(),
            incompatible_reason: None,
            status: status.to_string(),
            enabled: true,
            first_seen_at: now.clone(),
            last_seen_at: now.clone(),
            missing_since,
            deleted_at: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    #[test]
    fn test_order_change_and_rename_preserve_identity() {
        let yaml1 = r#"
proxies:
  - { name: "HK-1", type: ss, server: hk1.test, port: 443, cipher: aes-128-gcm, password: "p1" }
  - { name: "US-1", type: ss, server: us1.test, port: 443, cipher: aes-128-gcm, password: "p2" }
"#;
        let yaml2 = r#"
proxies:
  - { name: "US-1", type: ss, server: us1.test, port: 443, cipher: aes-128-gcm, password: "p2" }
  - { name: "HK-1-Renamed", type: ss, server: hk1.test, port: 443, cipher: aes-128-gcm, password: "p1" }
"#;
        let n1 = parse_mihomo_yaml_proxies(yaml1).unwrap();
        let n2 = parse_mihomo_yaml_proxies(yaml2).unwrap();
        let existing = vec![
            make_existing("n1", "subA", &n1[0], "ACTIVE", None),
            make_existing("n2", "subA", &n1[1], "ACTIVE", None),
        ];
        let plan = compute_subscription_diff("A01", &existing, &n2, 72, 50, false, Utc::now()).unwrap();
        assert_eq!(plan.summary.unchanged, 1);
        assert_eq!(plan.summary.renamed, 1);
        assert_eq!(plan.summary.added, 0);
        assert_eq!(plan.summary.missing, 0);
    }

    #[test]
    fn test_missing_recovery_and_grace_expiry() {
        let yaml = r#"
proxies:
  - { name: "HK-1", type: ss, server: hk1.test, port: 443, cipher: aes-128-gcm, password: "p1" }
  - { name: "HK-2", type: ss, server: hk2.test, port: 443, cipher: aes-128-gcm, password: "p2" }
"#;
        let nodes = parse_mihomo_yaml_proxies(yaml).unwrap();
        let old_missing = (Utc::now() - Duration::hours(80)).to_rfc3339();
        let existing = vec![
            make_existing("n1", "subA", &nodes[0], "MISSING", Some(Utc::now().to_rfc3339())),
            make_existing("n2", "subA", &nodes[1], "MISSING", Some(old_missing)),
        ];
        // n1 reappears, n2 stays absent past 72h grace period
        let plan = compute_subscription_diff(
            "A01",
            &existing,
            &[nodes[0].clone()],
            72,
            50,
            false,
            Utc::now(),
        )
        .unwrap();
        assert_eq!(plan.summary.recovered, 1);
        assert_eq!(plan.summary.deleted, 1);
    }

    #[test]
    fn test_empty_result_protection_blocks_wipeout() {
        let yaml = r#"
proxies:
  - { name: "HK-1", type: ss, server: hk1.test, port: 443, cipher: aes-128-gcm, password: "p1" }
"#;
        let nodes = parse_mihomo_yaml_proxies(yaml).unwrap();
        let existing = vec![make_existing("n1", "subA", &nodes[0], "ACTIVE", None)];
        let res = compute_subscription_diff("A01", &existing, &[], 72, 50, false, Utc::now());
        assert!(matches!(res, Err(DiffProtectionError::EmptyResult { .. })));
    }

    #[test]
    fn test_ambiguous_identity_does_not_overwrite() {
        // Two existing nodes on same endpoint with different passwords; incoming has two different new passwords
        let yaml1 = r#"
proxies:
  - { name: "N1", type: ss, server: same.test, port: 443, cipher: aes-128-gcm, password: "old1" }
  - { name: "N2", type: ss, server: same.test, port: 443, cipher: aes-128-gcm, password: "old2" }
"#;
        let yaml2 = r#"
proxies:
  - { name: "N3", type: ss, server: same.test, port: 443, cipher: aes-128-gcm, password: "new1" }
  - { name: "N4", type: ss, server: same.test, port: 443, cipher: aes-128-gcm, password: "new2" }
"#;
        let n1 = parse_mihomo_yaml_proxies(yaml1).unwrap();
        let n2 = parse_mihomo_yaml_proxies(yaml2).unwrap();
        let existing = vec![
            make_existing("e1", "subA", &n1[0], "ACTIVE", None),
            make_existing("e2", "subA", &n1[1], "ACTIVE", None),
        ];
        let plan = compute_subscription_diff("A01", &existing, &n2, 72, 50, false, Utc::now()).unwrap();
        assert_eq!(plan.summary.ambiguous, 2);
        assert_eq!(plan.summary.modified, 0);
        assert_eq!(plan.summary.missing, 2);
    }

    #[test]
    fn test_port_hopping_preserves_node_identity() {
        let yaml1 = r#"
proxies:
  - { name: "HK-HY2", type: hysteria2, server: hk.example.xyz, port: 21170, password: "pw" }
"#;
        let yaml2 = r#"
proxies:
  - { name: "HK-HY2", type: hysteria2, server: hk.example.xyz, port: 21949, password: "pw" }
"#;
        let n1 = parse_mihomo_yaml_proxies(yaml1).unwrap();
        let n2 = parse_mihomo_yaml_proxies(yaml2).unwrap();
        let existing = vec![make_existing("e1", "subA", &n1[0], "ACTIVE", None)];
        let plan = compute_subscription_diff("A01", &existing, &n2, 72, 50, false, Utc::now()).unwrap();
        assert_eq!(plan.summary.modified, 1);
        assert_eq!(plan.summary.added, 0);
        assert_eq!(plan.summary.missing, 0);
    }

    #[test]
    fn test_incompatible_and_ambiguous_stay_unchanged_until_config_changes() {
        let yaml = r#"
proxies:
  - { name: "N1", type: ss, server: s1.test, port: 443, cipher: aes-128-gcm, password: "p1" }
  - { name: "N2", type: ss, server: s2.test, port: 443, cipher: aes-128-gcm, password: "p2" }
"#;
        let nodes = parse_mihomo_yaml_proxies(yaml).unwrap();
        // Suppose N1 was marked INCOMPATIBLE by mihomo -t, and N2 is pending IDENTITY_AMBIGUOUS
        let existing = vec![
            make_existing("e1", "subA", &nodes[0], "INCOMPATIBLE", None),
            make_existing("e2", "subA", &nodes[1], "IDENTITY_AMBIGUOUS", None),
        ];
        let plan = compute_subscription_diff("A01", &existing, &nodes, 72, 50, false, Utc::now()).unwrap();
        assert_eq!(plan.summary.unchanged, 2);
        assert_eq!(plan.summary.modified, 0);
        assert_eq!(plan.summary.incompatible, 1);
        assert_eq!(plan.summary.ambiguous, 1);
        for action in &plan.actions {
            match action {
                DiffAction::Unchanged { existing_id, existing_status, .. } => {
                    if existing_id == "e1" {
                        assert_eq!(existing_status, "INCOMPATIBLE");
                    } else {
                        assert_eq!(existing_status, "IDENTITY_AMBIGUOUS");
                    }
                }
                other => panic!("Expected Unchanged, got {:?}", other),
            }
        }
    }
}
