use crate::auth::redact_url;
use crate::db::Database;
use crate::models::*;
use crate::normalizer::{build_redacted_config_summary, infer_node_udp_configured};
use crate::proxy_pool::{normalize_region_filter, region_label, resolve_node_region};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use std::collections::HashMap;
use uuid::Uuid;

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{}]:{}", host, port)
    } else {
        format!("{}:{}", host, port)
    }
}

/// Runtime filter hints `(egress_country_code, egress_region, udp_ok)` for a node.
pub type NodeRegionHint = (Option<String>, Option<String>, Option<bool>);
/// Mapping of `node_id` to its runtime region & UDP hint tuple.
pub type NodeRegionHints = HashMap<String, NodeRegionHint>;

fn matches_udp_filter(udp_filter: &str, udp_configured: bool, udp_ok: Option<bool>) -> bool {
    match udp_filter {
        "supported" | "true" | "ok" => udp_ok == Some(true),
        "unsupported" | "false" | "fail" => {
            udp_ok == Some(false) || (udp_ok.is_none() && !udp_configured)
        }
        "untested" | "unknown" => udp_ok.is_none() && udp_configured,
        _ => true,
    }
}

impl Database {
    // ================= Settings =================

    pub fn get_settings(&self) -> rusqlite::Result<SystemSettings> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
            let mut map = HashMap::new();
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (k, v) = row?;
                map.insert(k, v);
            }
            Ok(SystemSettings {
                port_pool_start: map
                    .get("port_pool_start")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(20000),
                port_pool_end: map
                    .get("port_pool_end")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(29999),
                group_port_pool_start: map
                    .get("group_port_pool_start")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(30000),
                group_port_pool_end: map
                    .get("group_port_pool_end")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(30999),
                delete_grace_hours: map
                    .get("delete_grace_hours")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(72),
                default_sync_interval_minutes: map
                    .get("default_sync_interval_minutes")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(360),
                listen_ip: map
                    .get("listen_ip")
                    .cloned()
                    .unwrap_or_else(|| "0.0.0.0".to_string()),
                lan_ip: map
                    .get("lan_ip")
                    .cloned()
                    .unwrap_or_else(|| "127.0.0.1".to_string()),
                proxy_auth_enabled: map
                    .get("proxy_auth_enabled")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(false),
                bypass_private_network: map
                    .get("bypass_private_network")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(false),
                external_api_enabled: map
                    .get("external_api_enabled")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(true),
                external_api_ip_whitelist: map
                    .get("external_api_ip_whitelist")
                    .cloned()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| crate::net_acl::DEFAULT_EXTERNAL_IP_WHITELIST.to_string()),
                external_api_cooldown_base_secs: map
                    .get("external_api_cooldown_base_secs")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(60),
                external_api_cooldown_max_secs: map
                    .get("external_api_cooldown_max_secs")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1800),
                external_api_failure_threshold: map
                    .get("external_api_failure_threshold")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1),
                external_api_expose_proxy_credentials: map
                    .get("external_api_expose_proxy_credentials")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(false),
                health_check_interval_minutes: map
                    .get("health_check_interval_minutes")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(30),
                health_check_target: map
                    .get("health_check_target")
                    .cloned()
                    .unwrap_or_else(|| "http://cp.cloudflare.com/generate_204".to_string()),
                drop_protection_threshold_pct: map
                    .get("drop_protection_threshold_pct")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(50),
                sub_store_base_url: map
                    .get("sub_store_base_url")
                    .cloned()
                    .unwrap_or_else(|| "http://127.0.0.1:3001".to_string()),
                log_retention_days: map
                    .get("log_retention_days")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(30),
                backup_keep_count: map
                    .get("backup_keep_count")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(20),
                system_state: map
                    .get("system_state")
                    .cloned()
                    .unwrap_or_else(|| "healthy".to_string()),
                connection_log_enabled: map
                    .get("connection_log_enabled")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(true),
                connection_log_retention_days: map
                    .get("connection_log_retention_days")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(7),
                connection_log_max_rows: map
                    .get("connection_log_max_rows")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(500_000),
                connection_log_sample_interval_ms: map
                    .get("connection_log_sample_interval_ms")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1000),
                connection_log_ignore_internal: map
                    .get("connection_log_ignore_internal")
                    .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                    .unwrap_or(true),
            })
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, value, now],
            )?;
            Ok(())
        })
    }

    pub fn is_lan_ip_manual(&self) -> rusqlite::Result<bool> {
        self.with_conn(|conn| {
            let val: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = 'lan_ip_manual'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(val
                .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                .unwrap_or(false))
        })
    }

    /// Updates `settings.lan_ip` to `detected` when not manually pinned.
    /// Returns `Ok(Some(old_ip))` if the stored IP changed.
    pub fn sync_detected_lan_ip(&self, detected: &str) -> rusqlite::Result<Option<String>> {
        let trimmed = detected.trim();
        if trimmed.is_empty() || trimmed == "127.0.0.1" || trimmed == "::1" || trimmed == "0.0.0.0"
        {
            return Ok(None);
        }
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let manual: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = 'lan_ip_manual'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if manual
                .map(|v| matches!(v.as_str(), "true" | "1" | "TRUE"))
                .unwrap_or(false)
            {
                return Ok(None);
            }
            let current: Option<String> = conn
                .query_row("SELECT value FROM settings WHERE key = 'lan_ip'", [], |r| {
                    r.get(0)
                })
                .optional()?;
            if current.as_deref() == Some(trimmed) {
                return Ok(None);
            }
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES ('lan_ip', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![trimmed, now],
            )?;
            Ok(Some(current.unwrap_or_default()))
        })
    }

    // ================= Subscriptions =================

    pub fn create_subscription(&self, req: &CreateSubscriptionReq) -> rusqlite::Result<SubscriptionRow> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let source_type = req.source_type.clone().unwrap_or_else(|| {
            if req.sub_store_ref.starts_with("http://") || req.sub_store_ref.starts_with("https://")
            {
                "direct_yaml".to_string()
            } else {
                "sub_store".to_string()
            }
        });
        let static_default_protocol = if req
            .static_default_protocol
            .trim()
            .eq_ignore_ascii_case("socks5")
        {
            "socks5".to_string()
        } else {
            "http".to_string()
        };

        self.with_conn(|conn| {
            // Allocate sequential short code like A01, A02, ...
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM subscriptions", [], |r| r.get(0))?;
            let mut idx = count + 1;
            let short_code = loop {
                let candidate = format!("A{:02}", idx);
                let exists: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM subscriptions WHERE short_code = ?1",
                    params![&candidate],
                    |r| r.get(0),
                )?;
                if exists == 0 {
                    break candidate;
                }
                idx += 1;
            };

            conn.execute(
                "INSERT INTO subscriptions (
                    id, short_code, name, source_type, sub_store_ref, output_format,
                    static_default_protocol, enabled, sync_interval_minutes, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    &id,
                    &short_code,
                    req.name.trim(),
                    &source_type,
                    req.sub_store_ref.trim(),
                    &req.output_format,
                    &static_default_protocol,
                    if req.enabled { 1 } else { 0 },
                    req.sync_interval_minutes,
                    &now,
                    &now,
                ],
            )?;

            conn.query_row(
                "SELECT id, short_code, name, source_type, sub_store_ref, output_format,
                        static_default_protocol, enabled, sync_interval_minutes, last_attempt_at,
                        last_success_at, last_error_code, last_error_message, last_node_count,
                        created_at, updated_at, deleted_at
                 FROM subscriptions WHERE id = ?1",
                params![&id],
                row_to_subscription,
            )
        })
    }

    pub fn get_subscription(&self, id: &str) -> rusqlite::Result<Option<SubscriptionRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT id, short_code, name, source_type, sub_store_ref, output_format,
                        static_default_protocol, enabled, sync_interval_minutes, last_attempt_at,
                        last_success_at, last_error_code, last_error_message, last_node_count,
                        created_at, updated_at, deleted_at
                 FROM subscriptions WHERE id = ?1",
                params![id],
                row_to_subscription,
            )
            .optional()
        })
    }

    pub fn list_subscriptions(&self, include_deleted: bool) -> rusqlite::Result<Vec<SubscriptionRow>> {
        self.with_conn(|conn| {
            let sql = if include_deleted {
                "SELECT id, short_code, name, source_type, sub_store_ref, output_format,
                        static_default_protocol, enabled, sync_interval_minutes, last_attempt_at,
                        last_success_at, last_error_code, last_error_message, last_node_count,
                        created_at, updated_at, deleted_at
                 FROM subscriptions ORDER BY created_at ASC"
            } else {
                "SELECT id, short_code, name, source_type, sub_store_ref, output_format,
                        static_default_protocol, enabled, sync_interval_minutes, last_attempt_at,
                        last_success_at, last_error_code, last_error_message, last_node_count,
                        created_at, updated_at, deleted_at
                 FROM subscriptions WHERE deleted_at IS NULL ORDER BY created_at ASC"
            };
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map([], row_to_subscription)?;
            rows.collect()
        })
    }

    pub fn list_subscription_dtos(
        &self,
        include_deleted: bool,
        page: i64,
        page_size: i64,
    ) -> rusqlite::Result<PaginatedResponse<SubscriptionDto>> {
        let all = self.list_subscriptions(include_deleted)?;
        let total = all.len() as i64;
        let offset = ((page - 1).max(0) * page_size) as usize;
        let slice: Vec<_> = all
            .into_iter()
            .skip(offset)
            .take(page_size as usize)
            .collect();

        let mut items = Vec::with_capacity(slice.len());
        for s in slice {
            let dto = self.subscription_to_dto(&s)?;
            items.push(dto);
        }
        Ok(PaginatedResponse {
            items,
            total,
            page,
            page_size,
        })
    }

    pub fn subscription_to_dto(&self, s: &SubscriptionRow) -> rusqlite::Result<SubscriptionDto> {
        let (active_node_count, allocated_port_count) = self.with_conn(|conn| {
            let active: i64 = conn.query_row(
                "SELECT COUNT(*) FROM nodes WHERE subscription_id = ?1 AND status = 'ACTIVE'",
                params![&s.id],
                |r| r.get(0),
            )?;
            let ports: i64 = conn.query_row(
                "SELECT COUNT(*) FROM port_allocations p
                 JOIN nodes n ON p.node_id = n.id
                 WHERE n.subscription_id = ?1 AND p.status IN ('allocated', 'reserved')",
                params![&s.id],
                |r| r.get(0),
            )?;
            Ok((active, ports))
        })?;
        let (static_line_count, sub_store_ref_redacted) = if s.source_type == "static_list" {
            let count = crate::normalizer::count_static_list_entries(&s.sub_store_ref);
            (count, format!("static_list ({} entries)", count))
        } else {
            (0, redact_url(&s.sub_store_ref))
        };
        Ok(SubscriptionDto {
            id: s.id.clone(),
            short_code: s.short_code.clone(),
            name: s.name.clone(),
            source_type: s.source_type.clone(),
            sub_store_ref_redacted,
            output_format: s.output_format.clone(),
            static_default_protocol: s.static_default_protocol.clone(),
            static_line_count,
            enabled: s.enabled,
            sync_interval_minutes: s.sync_interval_minutes,
            last_attempt_at: s.last_attempt_at.clone(),
            last_success_at: s.last_success_at.clone(),
            last_error_code: s.last_error_code.clone(),
            last_error_message: s.last_error_message.clone(),
            last_node_count: s.last_node_count,
            active_node_count,
            allocated_port_count,
            created_at: s.created_at.clone(),
            updated_at: s.updated_at.clone(),
            deleted_at: s.deleted_at.clone(),
        })
    }

    pub fn update_subscription(
        &self,
        id: &str,
        req: &UpdateSubscriptionReq,
    ) -> rusqlite::Result<Option<SubscriptionRow>> {
        let existing = match self.get_subscription(id)? {
            Some(s) => s,
            None => return Ok(None),
        };
        let now = Utc::now().to_rfc3339();
        let name = req.name.as_deref().map(str::trim).unwrap_or(&existing.name);
        let sub_store_ref = req
            .sub_store_ref
            .as_deref()
            .map(str::trim)
            .unwrap_or(&existing.sub_store_ref);
        let source_type = req.source_type.clone().unwrap_or_else(|| {
            if existing.source_type == "static_list" {
                "static_list".to_string()
            } else if req.sub_store_ref.is_some() {
                if sub_store_ref.starts_with("http://") || sub_store_ref.starts_with("https://") {
                    "direct_yaml".to_string()
                } else {
                    "sub_store".to_string()
                }
            } else {
                existing.source_type.clone()
            }
        });
        let output_format = req
            .output_format
            .as_deref()
            .unwrap_or(&existing.output_format);
        let static_default_protocol = match req.static_default_protocol.as_deref() {
            Some(p) if p.trim().eq_ignore_ascii_case("socks5") => "socks5".to_string(),
            Some(_) => "http".to_string(),
            None => existing.static_default_protocol.clone(),
        };
        let enabled = req.enabled.unwrap_or(existing.enabled);
        let sync_interval = req
            .sync_interval_minutes
            .unwrap_or(existing.sync_interval_minutes);

        self.with_conn(|conn| {
            conn.execute(
                "UPDATE subscriptions
                 SET name = ?1, source_type = ?2, sub_store_ref = ?3, output_format = ?4,
                     static_default_protocol = ?5, enabled = ?6, sync_interval_minutes = ?7,
                     updated_at = ?8
                 WHERE id = ?9",
                params![
                    name,
                    &source_type,
                    sub_store_ref,
                    output_format,
                    &static_default_protocol,
                    if enabled { 1 } else { 0 },
                    sync_interval,
                    &now,
                    id,
                ],
            )?;
            conn.query_row(
                "SELECT id, short_code, name, source_type, sub_store_ref, output_format,
                        static_default_protocol, enabled, sync_interval_minutes, last_attempt_at,
                        last_success_at, last_error_code, last_error_message, last_node_count,
                        created_at, updated_at, deleted_at
                 FROM subscriptions WHERE id = ?1",
                params![id],
                row_to_subscription,
            )
            .optional()
        })
    }

    pub fn soft_delete_subscription(&self, id: &str) -> rusqlite::Result<bool> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let n = conn.execute(
                "UPDATE subscriptions SET enabled = 0, deleted_at = ?1, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![&now, id],
            )?;
            Ok(n > 0)
        })
    }

    pub fn update_subscription_sync_status(
        &self,
        id: &str,
        success: bool,
        node_count: Option<i64>,
        error_code: Option<&str>,
        error_message: Option<&str>,
    ) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            if success {
                conn.execute(
                    "UPDATE subscriptions
                     SET last_attempt_at = ?1, last_success_at = ?1,
                         last_error_code = NULL, last_error_message = NULL,
                         last_node_count = COALESCE(?2, last_node_count),
                         updated_at = ?1
                     WHERE id = ?3",
                    params![&now, node_count, id],
                )?;
            } else {
                conn.execute(
                    "UPDATE subscriptions
                     SET last_attempt_at = ?1,
                         last_error_code = ?2, last_error_message = ?3,
                         updated_at = ?1
                     WHERE id = ?4",
                    params![&now, error_code, error_message, id],
                )?;
            }
            Ok(())
        })
    }

    // ================= Nodes =================

    pub fn get_nodes_by_subscription(&self, sub_id: &str) -> rusqlite::Result<Vec<NodeRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, subscription_id, source_node_id, logical_key, config_fingerprint,
                        display_name, mihomo_name, protocol, server, server_port,
                        normalized_config, incompatible_reason, status, enabled,
                        first_seen_at, last_seen_at, missing_since, deleted_at,
                        created_at, updated_at
                 FROM nodes WHERE subscription_id = ?1 ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map(params![sub_id], row_to_node)?;
            rows.collect()
        })
    }

    pub fn get_node(&self, node_id: &str) -> rusqlite::Result<Option<NodeRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT id, subscription_id, source_node_id, logical_key, config_fingerprint,
                        display_name, mihomo_name, protocol, server, server_port,
                        normalized_config, incompatible_reason, status, enabled,
                        first_seen_at, last_seen_at, missing_since, deleted_at,
                        created_at, updated_at
                 FROM nodes WHERE id = ?1",
                params![node_id],
                row_to_node,
            )
            .optional()
        })
    }

    /// Returns all runnable (ACTIVE + enabled + belonging to enabled non-deleted subscription + has allocated port) nodes.
    pub fn get_runnable_nodes_with_ports(&self) -> rusqlite::Result<Vec<(NodeRow, u16)>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT n.id, n.subscription_id, n.source_node_id, n.logical_key, n.config_fingerprint,
                        n.display_name, n.mihomo_name, n.protocol, n.server, n.server_port,
                        n.normalized_config, n.incompatible_reason, n.status, n.enabled,
                        n.first_seen_at, n.last_seen_at, n.missing_since, n.deleted_at,
                        n.created_at, n.updated_at, p.port
                 FROM nodes n
                 JOIN subscriptions s ON n.subscription_id = s.id
                 JOIN port_allocations p ON p.node_id = n.id
                 WHERE s.enabled = 1 AND s.deleted_at IS NULL
                   AND n.status = 'ACTIVE' AND n.enabled = 1
                   AND p.status = 'allocated'
                 ORDER BY p.port ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                let node = row_to_node(r)?;
                let port: u16 = r.get(20)?;
                Ok((node, port))
            })?;
            rows.collect()
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_nodes_dto(
        &self,
        subscription_id: Option<&str>,
        protocol: Option<&str>,
        region: Option<&str>,
        udp: Option<&str>,
        status: Option<&str>,
        enabled: Option<bool>,
        search: Option<&str>,
        sort: Option<&str>,
        page: i64,
        page_size: i64,
    ) -> rusqlite::Result<PaginatedResponse<NodeDto>> {
        self.with_conn(|conn| {
            let mut conditions = vec!["s.deleted_at IS NULL".to_string()];
            let mut bind_vals: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

            if let Some(sub_id) = subscription_id.filter(|s| !s.is_empty()) {
                conditions.push("n.subscription_id = ?".to_string());
                bind_vals.push(Box::new(sub_id.to_string()));
            }
            if let Some(proto) = protocol.filter(|s| !s.is_empty()) {
                conditions.push("n.protocol = ?".to_string());
                bind_vals.push(Box::new(proto.to_lowercase()));
            }
            if let Some(st) = status.filter(|s| !s.is_empty()) {
                conditions.push("n.status = ?".to_string());
                bind_vals.push(Box::new(st.to_uppercase()));
            }
            if let Some(en) = enabled {
                conditions.push("n.enabled = ?".to_string());
                bind_vals.push(Box::new(if en { 1i64 } else { 0i64 }));
            }
            if let Some(q) = search.filter(|s| !s.trim().is_empty()) {
                let like = format!("%{}%", q.trim());
                conditions.push(
                    "(n.display_name LIKE ? OR n.server LIKE ? OR CAST(n.server_port AS TEXT) LIKE ? OR CAST(COALESCE(p.port, 0) AS TEXT) LIKE ? OR n.mihomo_name LIKE ? OR COALESCE(n.egress_ip, '') LIKE ? OR COALESCE(n.egress_region, '') LIKE ?)"
                        .to_string(),
                );
                for _ in 0..7 {
                    bind_vals.push(Box::new(like.clone()));
                }
            }

            let where_clause = format!("WHERE {}", conditions.join(" AND "));
            let order_by = match sort.unwrap_or("port_asc") {
                "port_desc" => "ORDER BY p.port DESC, n.display_name ASC",
                "name_asc" => "ORDER BY n.display_name ASC",
                "name_desc" => "ORDER BY n.display_name DESC",
                "updated_desc" => "ORDER BY n.updated_at DESC",
                "protocol_asc" => "ORDER BY n.protocol ASC, p.port ASC",
                _ => "ORDER BY CASE WHEN p.port IS NULL THEN 1 ELSE 0 END, p.port ASC, n.created_at ASC",
            };

            let region_filter = region
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(normalize_region_filter);
            let udp_filter = udp
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);

            let map_node_dto = |r: &Row<'_>| -> rusqlite::Result<NodeDto> {
                let node = row_to_node(r)?;
                let sub_name: String = r.get(20)?;
                let sub_short: String = r.get(21)?;
                let local_port: Option<u16> = r.get(22)?;
                let port_status: Option<String> = r.get(23)?;
                let latest_listener_status: Option<String> = r.get(24)?;
                let latest_proxy_status: Option<String> = r.get(25)?;
                let latest_latency_ms: Option<i64> = r.get(26)?;
                let latest_egress_ip: Option<String> = r.get(27)?;
                let egress_cc: Option<String> = r.get(28)?;
                let egress_reg: Option<String> = r.get(29)?;
                let egress_checked_at: Option<String> = r.get(30)?;
                let latest_checked_at: Option<String> = r.get(31)?;
                let udp_ok_int: Option<i64> = r.get(32)?;
                let udp_checked_at: Option<String> = r.get(33)?;
                let udp_configured =
                    infer_node_udp_configured(&node.protocol, &node.normalized_config);
                let (region_code, region_name, region_source) = resolve_node_region(
                    &node.display_name,
                    egress_cc.as_deref(),
                    egress_reg.as_deref(),
                );
                Ok(NodeDto {
                    config_summary: build_redacted_config_summary(&node.normalized_config),
                    id: node.id,
                    subscription_id: node.subscription_id,
                    subscription_name: sub_name,
                    subscription_short_code: sub_short,
                    source_node_id: node.source_node_id,
                    logical_key: node.logical_key,
                    config_fingerprint: node.config_fingerprint,
                    display_name: node.display_name,
                    mihomo_name: node.mihomo_name,
                    protocol: node.protocol,
                    server: node.server,
                    server_port: node.server_port,
                    incompatible_reason: node.incompatible_reason,
                    status: node.status,
                    enabled: node.enabled,
                    local_port,
                    port_status,
                    region_code,
                    region_name,
                    region_source,
                    latest_listener_status,
                    latest_proxy_status,
                    latest_latency_ms,
                    latest_egress_ip,
                    egress_checked_at,
                    udp_configured,
                    udp_ok: udp_ok_int.map(|v| v != 0),
                    udp_checked_at,
                    latest_checked_at,
                    first_seen_at: node.first_seen_at,
                    last_seen_at: node.last_seen_at,
                    missing_since: node.missing_since,
                    deleted_at: node.deleted_at,
                    created_at: node.created_at,
                    updated_at: node.updated_at,
                })
            };

            let base_select = "SELECT n.id, n.subscription_id, n.source_node_id, n.logical_key, n.config_fingerprint,
                        n.display_name, n.mihomo_name, n.protocol, n.server, n.server_port,
                        n.normalized_config, n.incompatible_reason, n.status, n.enabled,
                        n.first_seen_at, n.last_seen_at, n.missing_since, n.deleted_at,
                        n.created_at, n.updated_at,
                        s.name, s.short_code, p.port, p.status,
                        h.listener_status, h.proxy_status, h.latency_ms,
                        COALESCE(NULLIF(h.egress_ip, ''), n.egress_ip),
                        COALESCE(NULLIF(h.egress_country_code, ''), n.egress_country_code),
                        COALESCE(NULLIF(h.egress_region, ''), n.egress_region),
                        n.egress_checked_at,
                        h.checked_at,
                        COALESCE(n.udp_ok, h.udp_ok),
                        n.udp_checked_at
                 FROM nodes n
                 JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN port_allocations p ON p.node_id = n.id
                 LEFT JOIN node_health_checks h ON h.id = (
                    SELECT id FROM node_health_checks WHERE node_id = n.id ORDER BY checked_at DESC LIMIT 1
                 )";

            if region_filter.is_some() || udp_filter.is_some() {
                let data_sql = format!("{} {} {}", base_select, where_clause, order_by);
                let params_refs: Vec<&dyn rusqlite::ToSql> =
                    bind_vals.iter().map(|b| b.as_ref()).collect();
                let mut stmt = conn.prepare(&data_sql)?;
                let rows = stmt.query_map(params_refs.as_slice(), map_node_dto)?;
                let all_items: Vec<NodeDto> = rows
                    .collect::<rusqlite::Result<Vec<_>>>()?
                    .into_iter()
                    .filter(|dto| {
                        if let Some(ref target_region) = region_filter {
                            let ok = if target_region == "OTHER" || target_region == "UNKNOWN" {
                                dto.region_code.is_none()
                            } else {
                                dto.region_code.as_deref() == Some(target_region.as_str())
                            };
                            if !ok {
                                return false;
                            }
                        }
                        if let Some(ref uf) = udp_filter {
                            if !matches_udp_filter(uf, dto.udp_configured, dto.udp_ok) {
                                return false;
                            }
                        }
                        true
                    })
                    .collect();
                let total = all_items.len() as i64;
                let offset = ((page - 1).max(0) * page_size) as usize;
                let items = all_items
                    .into_iter()
                    .skip(offset)
                    .take(page_size as usize)
                    .collect();
                return Ok(PaginatedResponse {
                    items,
                    total,
                    page,
                    page_size,
                });
            }

            let count_sql = format!(
                "SELECT COUNT(*) FROM nodes n
                 JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN port_allocations p ON p.node_id = n.id
                 {}",
                where_clause
            );
            let params_refs: Vec<&dyn rusqlite::ToSql> =
                bind_vals.iter().map(|b| b.as_ref()).collect();
            let total: i64 = conn.query_row(&count_sql, params_refs.as_slice(), |r| r.get(0))?;

            let offset = (page - 1).max(0) * page_size;
            let data_sql = format!(
                "{} {} {} LIMIT ? OFFSET ?",
                base_select, where_clause, order_by
            );

            let mut full_binds: Vec<&dyn rusqlite::ToSql> =
                bind_vals.iter().map(|b| b.as_ref()).collect();
            full_binds.push(&page_size);
            full_binds.push(&offset);

            let mut stmt = conn.prepare(&data_sql)?;
            let rows = stmt.query_map(full_binds.as_slice(), map_node_dto)?;
            let items: Vec<NodeDto> = rows.collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(PaginatedResponse {
                items,
                total,
                page,
                page_size,
            })
        })
    }

    pub fn get_node_dto(&self, node_id: &str) -> rusqlite::Result<Option<NodeDto>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT n.id, n.subscription_id, n.source_node_id, n.logical_key, n.config_fingerprint,
                        n.display_name, n.mihomo_name, n.protocol, n.server, n.server_port,
                        n.normalized_config, n.incompatible_reason, n.status, n.enabled,
                        n.first_seen_at, n.last_seen_at, n.missing_since, n.deleted_at,
                        n.created_at, n.updated_at,
                        s.name, s.short_code, p.port, p.status,
                        h.listener_status, h.proxy_status, h.latency_ms,
                        COALESCE(NULLIF(h.egress_ip, ''), n.egress_ip),
                        COALESCE(NULLIF(h.egress_country_code, ''), n.egress_country_code),
                        COALESCE(NULLIF(h.egress_region, ''), n.egress_region),
                        n.egress_checked_at,
                        h.checked_at,
                        COALESCE(n.udp_ok, h.udp_ok),
                        n.udp_checked_at
                 FROM nodes n
                 JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN port_allocations p ON p.node_id = n.id
                 LEFT JOIN node_health_checks h ON h.id = (
                    SELECT id FROM node_health_checks WHERE node_id = n.id ORDER BY checked_at DESC LIMIT 1
                 )
                 WHERE n.id = ?1",
                params![node_id],
                |r| {
                    let node = row_to_node(r)?;
                    let egress_cc: Option<String> = r.get(28)?;
                    let egress_reg: Option<String> = r.get(29)?;
                    let udp_ok_int: Option<i64> = r.get(32)?;
                    let udp_checked_at: Option<String> = r.get(33)?;
                    let udp_configured =
                        infer_node_udp_configured(&node.protocol, &node.normalized_config);
                    let (region_code, region_name, region_source) = resolve_node_region(
                        &node.display_name,
                        egress_cc.as_deref(),
                        egress_reg.as_deref(),
                    );
                    Ok(NodeDto {
                        config_summary: build_redacted_config_summary(&node.normalized_config),
                        id: node.id,
                        subscription_id: node.subscription_id,
                        subscription_name: r.get(20)?,
                        subscription_short_code: r.get(21)?,
                        source_node_id: node.source_node_id,
                        logical_key: node.logical_key,
                        config_fingerprint: node.config_fingerprint,
                        display_name: node.display_name,
                        mihomo_name: node.mihomo_name,
                        protocol: node.protocol,
                        server: node.server,
                        server_port: node.server_port,
                        incompatible_reason: node.incompatible_reason,
                        status: node.status,
                        enabled: node.enabled,
                        local_port: r.get(22)?,
                        port_status: r.get(23)?,
                        region_code,
                        region_name,
                        region_source,
                        latest_listener_status: r.get(24)?,
                        latest_proxy_status: r.get(25)?,
                        latest_latency_ms: r.get(26)?,
                        latest_egress_ip: r.get(27)?,
                        egress_checked_at: r.get(30)?,
                        udp_configured,
                        udp_ok: udp_ok_int.map(|v| v != 0),
                        udp_checked_at,
                        latest_checked_at: r.get(31)?,
                        first_seen_at: node.first_seen_at,
                        last_seen_at: node.last_seen_at,
                        missing_since: node.missing_since,
                        deleted_at: node.deleted_at,
                        created_at: node.created_at,
                        updated_at: node.updated_at,
                    })
                },
            )
            .optional()
        })
    }

    pub fn update_node_egress(
        &self,
        node_id: &str,
        egress_ip: &str,
        country_code: Option<&str>,
        region: Option<&str>,
        checked_at: &str,
    ) -> rusqlite::Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE nodes
                 SET egress_ip = ?1,
                     egress_country_code = COALESCE(?2, egress_country_code),
                     egress_region = COALESCE(?3, egress_region),
                     egress_checked_at = ?4
                 WHERE id = ?5",
                params![egress_ip, country_code, region, checked_at, node_id],
            )?;
            Ok(())
        })
    }

    pub fn update_node_udp(
        &self,
        node_id: &str,
        udp_ok: bool,
        checked_at: &str,
    ) -> rusqlite::Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE nodes
                 SET udp_ok = ?1,
                     udp_checked_at = ?2
                 WHERE id = ?3",
                params![if udp_ok { 1i64 } else { 0i64 }, checked_at, node_id],
            )?;
            Ok(())
        })
    }

    pub fn list_node_regions(&self, subscription_id: Option<&str>) -> rusqlite::Result<Vec<RegionOptionDto>> {
        self.with_conn(|conn| {
            let mut counts: HashMap<String, i64> = HashMap::new();
            let (sql, bind): (&str, Option<&str>) = match subscription_id.filter(|s| !s.is_empty()) {
                Some(sub_id) => (
                    "SELECT n.display_name, n.egress_country_code, n.egress_region
                     FROM nodes n
                     JOIN subscriptions s ON n.subscription_id = s.id
                     WHERE s.deleted_at IS NULL AND n.status != 'DELETED' AND n.subscription_id = ?1",
                    Some(sub_id),
                ),
                None => (
                    "SELECT n.display_name, n.egress_country_code, n.egress_region
                     FROM nodes n
                     JOIN subscriptions s ON n.subscription_id = s.id
                     WHERE s.deleted_at IS NULL AND n.status != 'DELETED'",
                    None,
                ),
            };
            let mut stmt = conn.prepare(sql)?;
            let mut collect_row = |r: &Row<'_>| -> rusqlite::Result<()> {
                let dn: String = r.get(0)?;
                let cc: Option<String> = r.get(1)?;
                let reg: Option<String> = r.get(2)?;
                let (code, _, _) = resolve_node_region(&dn, cc.as_deref(), reg.as_deref());
                let key = code.unwrap_or_else(|| "OTHER".to_string());
                *counts.entry(key).or_insert(0) += 1;
                Ok(())
            };
            if let Some(sub_id) = bind {
                let mut rows = stmt.query(params![sub_id])?;
                while let Some(r) = rows.next()? {
                    collect_row(r)?;
                }
            } else {
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    collect_row(r)?;
                }
            }

            let mut list: Vec<RegionOptionDto> = counts
                .into_iter()
                .map(|(code, count)| {
                    let name = if code == "OTHER" {
                        "未知地区".to_string()
                    } else {
                        region_label(&code).unwrap_or(&code).to_string()
                    };
                    RegionOptionDto { code, name, count }
                })
                .collect();
            list.sort_by(|a, b| {
                let a_other = a.code == "OTHER";
                let b_other = b.code == "OTHER";
                a_other
                    .cmp(&b_other)
                    .then_with(|| b.count.cmp(&a.count))
                    .then_with(|| a.code.cmp(&b.code))
            });
            Ok(list)
        })
    }

    pub fn patch_node(
        &self,
        node_id: &str,
        enabled: Option<bool>,
        display_name: Option<&str>,
        resolve_status: Option<&str>,
    ) -> rusqlite::Result<Option<NodeRow>> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let existing: Option<NodeRow> = conn
                .query_row(
                    "SELECT id, subscription_id, source_node_id, logical_key, config_fingerprint,
                            display_name, mihomo_name, protocol, server, server_port,
                            normalized_config, incompatible_reason, status, enabled,
                            first_seen_at, last_seen_at, missing_since, deleted_at,
                            created_at, updated_at
                     FROM nodes WHERE id = ?1",
                    params![node_id],
                    row_to_node,
                )
                .optional()?;
            let Some(existing) = existing else {
                return Ok(None);
            };
            let new_enabled = enabled.unwrap_or(existing.enabled);
            let new_name = display_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&existing.display_name);
            let new_status = resolve_status.unwrap_or(&existing.status);
            let new_deleted_at = if new_status == "DELETED" {
                Some(now.as_str())
            } else {
                existing.deleted_at.as_deref()
            };

            conn.execute(
                "UPDATE nodes SET enabled = ?1, display_name = ?2, status = ?3, deleted_at = ?4, updated_at = ?5 WHERE id = ?6",
                params![
                    if new_enabled { 1 } else { 0 },
                    new_name,
                    new_status,
                    new_deleted_at,
                    &now,
                    node_id
                ],
            )?;

            if new_enabled != existing.enabled
                || new_name != existing.display_name
                || new_status != existing.status
            {
                let detail = if new_status != existing.status {
                    format!(
                        "status: {} -> {}, enabled: {} -> {}",
                        existing.status, new_status, existing.enabled, new_enabled
                    )
                } else {
                    format!("enabled: {} -> {}", existing.enabled, new_enabled)
                };
                conn.execute(
                    "INSERT INTO node_history (
                        id, node_id, sync_run_id, event_type, old_status, new_status,
                        old_display_name, new_display_name, old_fingerprint, new_fingerprint,
                        details_redacted, created_at
                     ) VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        Uuid::new_v4().to_string(),
                        node_id,
                        if new_status != existing.status {
                            "IDENTITY_RESOLVED"
                        } else {
                            "MANUAL_UPDATE"
                        },
                        &existing.status,
                        new_status,
                        &existing.display_name,
                        new_name,
                        &existing.config_fingerprint,
                        &existing.config_fingerprint,
                        detail,
                        &now,
                    ],
                )?;
            }

            conn.query_row(
                "SELECT id, subscription_id, source_node_id, logical_key, config_fingerprint,
                        display_name, mihomo_name, protocol, server, server_port,
                        normalized_config, incompatible_reason, status, enabled,
                        first_seen_at, last_seen_at, missing_since, deleted_at,
                        created_at, updated_at
                 FROM nodes WHERE id = ?1",
                params![node_id],
                row_to_node,
            )
            .optional()
        })
    }

    pub fn batch_set_nodes_enabled(&self, node_ids: &[String], enabled: bool) -> rusqlite::Result<usize> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            let mut updated = 0usize;
            for id in node_ids {
                let n = tx.execute(
                    "UPDATE nodes SET enabled = ?1, updated_at = ?2 WHERE id = ?3",
                    params![if enabled { 1 } else { 0 }, &now, id],
                )?;
                updated += n;
            }
            tx.commit()?;
            Ok(updated)
        })
    }

    pub fn get_node_history(&self, node_id: &str, limit: i64) -> rusqlite::Result<Vec<NodeHistoryRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, node_id, sync_run_id, event_type, old_status, new_status,
                        old_display_name, new_display_name, old_fingerprint, new_fingerprint,
                        details_redacted, created_at
                 FROM node_history WHERE node_id = ?1 ORDER BY created_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![node_id, limit], |r| {
                Ok(NodeHistoryRow {
                    id: r.get(0)?,
                    node_id: r.get(1)?,
                    sync_run_id: r.get(2)?,
                    event_type: r.get(3)?,
                    old_status: r.get(4)?,
                    new_status: r.get(5)?,
                    old_display_name: r.get(6)?,
                    new_display_name: r.get(7)?,
                    old_fingerprint: r.get(8)?,
                    new_fingerprint: r.get(9)?,
                    details_redacted: r.get(10)?,
                    created_at: r.get(11)?,
                })
            })?;
            rows.collect()
        })
    }

    pub fn mark_node_incompatible(&self, node_id: &str, reason: &str) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE nodes SET status = 'INCOMPATIBLE', incompatible_reason = ?1, updated_at = ?2 WHERE id = ?3",
                params![reason, &now, node_id],
            )?;
            conn.execute(
                "INSERT INTO node_history (
                    id, node_id, sync_run_id, event_type, old_status, new_status,
                    details_redacted, created_at
                 ) VALUES (?1, ?2, NULL, 'MARKED_INCOMPATIBLE', 'ACTIVE', 'INCOMPATIBLE', ?3, ?4)",
                params![Uuid::new_v4().to_string(), node_id, reason, &now],
            )?;
            Ok(())
        })
    }

    // ================= Ports =================

    pub fn get_port_for_node(&self, node_id: &str) -> rusqlite::Result<Option<PortAllocationRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT port, node_id, group_id, status, allocated_at, reserved_until, released_at, updated_at
                 FROM port_allocations WHERE node_id = ?1",
                params![node_id],
                row_to_port_alloc,
            )
            .optional()
        })
    }

    pub fn get_port_for_group(&self, group_id: &str) -> rusqlite::Result<Option<PortAllocationRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT port, node_id, group_id, status, allocated_at, reserved_until, released_at, updated_at
                 FROM port_allocations WHERE group_id = ?1",
                params![group_id],
                row_to_port_alloc,
            )
            .optional()
        })
    }

    pub fn get_all_group_ports(&self) -> rusqlite::Result<HashMap<String, u16>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT group_id, port FROM port_allocations
                 WHERE group_id IS NOT NULL AND status = 'allocated'",
            )?;
            let mut map = HashMap::new();
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?)))?;
            for row in rows {
                let (gid, port) = row?;
                map.insert(gid, port);
            }
            Ok(map)
        })
    }

    pub fn get_port_allocation(&self, port: u16) -> rusqlite::Result<Option<PortAllocationRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT port, node_id, group_id, status, allocated_at, reserved_until, released_at, updated_at
                 FROM port_allocations WHERE port = ?1",
                params![port],
                row_to_port_alloc,
            )
            .optional()
        })
    }

    pub fn list_all_port_allocations(&self) -> rusqlite::Result<Vec<PortAllocationRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT port, node_id, group_id, status, allocated_at, reserved_until, released_at, updated_at
                 FROM port_allocations ORDER BY port ASC",
            )?;
            let rows = stmt.query_map([], row_to_port_alloc)?;
            rows.collect()
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_ports_dto(
        &self,
        settings: &SystemSettings,
        subscription_id: Option<&str>,
        status: Option<&str>,
        udp: Option<&str>,
        search: Option<&str>,
        page: i64,
        page_size: i64,
    ) -> rusqlite::Result<PaginatedResponse<PortDto>> {
        self.with_conn(|conn| {
            let mut conditions = vec!["p.status != 'free'".to_string()];
            let mut bind_vals: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

            if let Some(sub_id) = subscription_id.filter(|s| !s.is_empty()) {
                conditions.push("n.subscription_id = ?".to_string());
                bind_vals.push(Box::new(sub_id.to_string()));
            }
            if let Some(st) = status.filter(|s| !s.is_empty()) {
                conditions.push("p.status = ?".to_string());
                bind_vals.push(Box::new(st.to_lowercase()));
            }
            if let Some(q) = search.filter(|s| !s.trim().is_empty()) {
                let like = format!("%{}%", q.trim());
                conditions.push(
                    "(CAST(p.port AS TEXT) LIKE ? OR COALESCE(n.display_name, '') LIKE ? OR COALESCE(s.name, '') LIKE ? OR COALESCE(n.egress_ip, '') LIKE ? OR COALESCE(n.egress_region, '') LIKE ? OR COALESCE(g.name, '') LIKE ?)"
                        .to_string(),
                );
                for _ in 0..6 {
                    bind_vals.push(Box::new(like.clone()));
                }
            }

            let where_clause = format!("WHERE {}", conditions.join(" AND "));
            let udp_filter = udp
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);

            let map_port_dto = |r: &Row<'_>| -> rusqlite::Result<PortDto> {
                let port: u16 = r.get(0)?;
                let node_id: Option<String> = r.get(1)?;
                let node_display_name: Option<String> = r.get(6)?;
                let node_protocol: Option<String> = r.get(8)?;
                let node_enabled_int: Option<i64> = r.get(10)?;
                let latest_egress_ip: Option<String> = r.get(16)?;
                let egress_cc: Option<String> = r.get(17)?;
                let egress_reg: Option<String> = r.get(18)?;
                let group_id: Option<String> = r.get(19)?;
                let group_name: Option<String> = r.get(20)?;
                let group_type: Option<String> = r.get(21)?;
                let node_norm_cfg: Option<String> = r.get(22)?;
                let udp_ok_int: Option<i64> = r.get(23)?;
                let udp_checked_at: Option<String> = r.get(24)?;
                let udp_configured = match (node_protocol.as_deref(), node_norm_cfg.as_deref()) {
                    (Some(proto), Some(cfg)) => Some(infer_node_udp_configured(proto, cfg)),
                    _ => None,
                };
                let port_kind = if group_id.is_some() {
                    "group".to_string()
                } else if node_id.is_some() {
                    "node".to_string()
                } else {
                    "unassigned".to_string()
                };
                let (region_code, region_name, region_source) = match node_display_name.as_deref() {
                    Some(dn) => resolve_node_region(dn, egress_cc.as_deref(), egress_reg.as_deref()),
                    None => (None, None, None),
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
                let local_hp = format_host_port(local_host, port);
                let lan_hp = format_host_port(lan_host, port);
                Ok(PortDto {
                    port,
                    status: r.get(2)?,
                    port_kind,
                    listen_ip: settings.listen_ip.clone(),
                    lan_ip: settings.lan_ip.clone(),
                    local_http_proxy: format!("http://{}", local_hp),
                    local_socks5_proxy: format!("socks5://{}", local_hp),
                    lan_http_proxy: format!("http://{}", lan_hp),
                    lan_socks5_proxy: format!("socks5://{}", lan_hp),
                    auth_enabled: settings.proxy_auth_enabled,
                    node_id,
                    node_display_name,
                    node_mihomo_name: r.get(7)?,
                    node_protocol,
                    node_status: r.get(9)?,
                    node_enabled: node_enabled_int.map(|v| v != 0),
                    group_id,
                    group_name,
                    group_type,
                    subscription_id: r.get(11)?,
                    subscription_name: r.get(12)?,
                    region_code,
                    region_name,
                    region_source,
                    latest_listener_status: r.get(13)?,
                    latest_proxy_status: r.get(14)?,
                    latest_latency_ms: r.get(15)?,
                    latest_egress_ip,
                    udp_configured,
                    udp_ok: udp_ok_int.map(|v| v != 0),
                    udp_checked_at,
                    allocated_at: r.get(3)?,
                    reserved_until: r.get(4)?,
                    released_at: r.get(5)?,
                })
            };

            let base_select = "SELECT p.port, p.node_id, p.status, p.allocated_at, p.reserved_until, p.released_at,
                        n.display_name, n.mihomo_name, n.protocol, n.status, n.enabled,
                        s.id, s.name,
                        h.listener_status, h.proxy_status, h.latency_ms,
                        COALESCE(NULLIF(h.egress_ip, ''), n.egress_ip),
                        COALESCE(NULLIF(h.egress_country_code, ''), n.egress_country_code),
                        COALESCE(NULLIF(h.egress_region, ''), n.egress_region),
                        p.group_id, g.name, g.group_type,
                        n.normalized_config,
                        COALESCE(n.udp_ok, h.udp_ok),
                        n.udp_checked_at
                 FROM port_allocations p
                 LEFT JOIN nodes n ON p.node_id = n.id
                 LEFT JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN proxy_groups g ON p.group_id = g.id
                 LEFT JOIN node_health_checks h ON h.id = (
                    SELECT id FROM node_health_checks WHERE node_id = n.id ORDER BY checked_at DESC LIMIT 1
                 )";

            if let Some(ref uf) = udp_filter {
                let data_sql = format!("{} {} ORDER BY p.port ASC", base_select, where_clause);
                let params_refs: Vec<&dyn rusqlite::ToSql> =
                    bind_vals.iter().map(|b| b.as_ref()).collect();
                let mut stmt = conn.prepare(&data_sql)?;
                let rows = stmt.query_map(params_refs.as_slice(), map_port_dto)?;
                let all_items: Vec<PortDto> = rows
                    .collect::<rusqlite::Result<Vec<_>>>()?
                    .into_iter()
                    .filter(|dto| {
                        let Some(cfg) = dto.udp_configured else {
                            return false;
                        };
                        matches_udp_filter(uf, cfg, dto.udp_ok)
                    })
                    .collect();
                let total = all_items.len() as i64;
                let offset = ((page - 1).max(0) * page_size) as usize;
                let items = all_items
                    .into_iter()
                    .skip(offset)
                    .take(page_size as usize)
                    .collect();
                return Ok(PaginatedResponse {
                    items,
                    total,
                    page,
                    page_size,
                });
            }

            let count_sql = format!(
                "SELECT COUNT(*) FROM port_allocations p
                 LEFT JOIN nodes n ON p.node_id = n.id
                 LEFT JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN proxy_groups g ON p.group_id = g.id
                 {}",
                where_clause
            );
            let params_refs: Vec<&dyn rusqlite::ToSql> =
                bind_vals.iter().map(|b| b.as_ref()).collect();
            let total: i64 = conn.query_row(&count_sql, params_refs.as_slice(), |r| r.get(0))?;

            let offset = (page - 1).max(0) * page_size;
            let data_sql = format!(
                "{} {} ORDER BY p.port ASC LIMIT ? OFFSET ?",
                base_select, where_clause
            );
            let mut full_binds: Vec<&dyn rusqlite::ToSql> =
                bind_vals.iter().map(|b| b.as_ref()).collect();
            full_binds.push(&page_size);
            full_binds.push(&offset);

            let mut stmt = conn.prepare(&data_sql)?;
            let rows = stmt.query_map(full_binds.as_slice(), map_port_dto)?;
            let items = rows.collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(PaginatedResponse {
                items,
                total,
                page,
                page_size,
            })
        })
    }

    pub fn get_port_dto(&self, settings: &SystemSettings, port: u16) -> rusqlite::Result<Option<PortDto>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT p.port, p.node_id, p.status, p.allocated_at, p.reserved_until, p.released_at,
                        n.display_name, n.mihomo_name, n.protocol, n.status, n.enabled,
                        s.id, s.name,
                        h.listener_status, h.proxy_status, h.latency_ms,
                        COALESCE(NULLIF(h.egress_ip, ''), n.egress_ip),
                        COALESCE(NULLIF(h.egress_country_code, ''), n.egress_country_code),
                        COALESCE(NULLIF(h.egress_region, ''), n.egress_region),
                        p.group_id, g.name, g.group_type,
                        n.normalized_config,
                        COALESCE(n.udp_ok, h.udp_ok),
                        n.udp_checked_at
                 FROM port_allocations p
                 LEFT JOIN nodes n ON p.node_id = n.id
                 LEFT JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN proxy_groups g ON p.group_id = g.id
                 LEFT JOIN node_health_checks h ON h.id = (
                    SELECT id FROM node_health_checks WHERE node_id = n.id ORDER BY checked_at DESC LIMIT 1
                 )
                 WHERE p.port = ?1",
                params![port],
                |r| {
                    let port: u16 = r.get(0)?;
                    let node_id: Option<String> = r.get(1)?;
                    let node_display_name: Option<String> = r.get(6)?;
                    let node_protocol: Option<String> = r.get(8)?;
                    let node_enabled_int: Option<i64> = r.get(10)?;
                    let latest_egress_ip: Option<String> = r.get(16)?;
                    let egress_cc: Option<String> = r.get(17)?;
                    let egress_reg: Option<String> = r.get(18)?;
                    let group_id: Option<String> = r.get(19)?;
                    let group_name: Option<String> = r.get(20)?;
                    let group_type: Option<String> = r.get(21)?;
                    let node_norm_cfg: Option<String> = r.get(22)?;
                    let udp_ok_int: Option<i64> = r.get(23)?;
                    let udp_checked_at: Option<String> = r.get(24)?;
                    let udp_configured = match (node_protocol.as_deref(), node_norm_cfg.as_deref()) {
                        (Some(proto), Some(cfg)) => Some(infer_node_udp_configured(proto, cfg)),
                        _ => None,
                    };
                    let port_kind = if group_id.is_some() {
                        "group".to_string()
                    } else if node_id.is_some() {
                        "node".to_string()
                    } else {
                        "unassigned".to_string()
                    };
                    let (region_code, region_name, region_source) = match node_display_name.as_deref() {
                        Some(dn) => resolve_node_region(dn, egress_cc.as_deref(), egress_reg.as_deref()),
                        None => (None, None, None),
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
                    let local_hp = format_host_port(local_host, port);
                    let lan_hp = format_host_port(lan_host, port);
                    Ok(PortDto {
                        port,
                        status: r.get(2)?,
                        port_kind,
                        listen_ip: settings.listen_ip.clone(),
                        lan_ip: settings.lan_ip.clone(),
                        local_http_proxy: format!("http://{}", local_hp),
                        local_socks5_proxy: format!("socks5://{}", local_hp),
                        lan_http_proxy: format!("http://{}", lan_hp),
                        lan_socks5_proxy: format!("socks5://{}", lan_hp),
                        auth_enabled: settings.proxy_auth_enabled,
                        node_id,
                        node_display_name,
                        node_mihomo_name: r.get(7)?,
                        node_protocol,
                        node_status: r.get(9)?,
                        node_enabled: node_enabled_int.map(|v| v != 0),
                        group_id,
                        group_name,
                        group_type,
                        subscription_id: r.get(11)?,
                        subscription_name: r.get(12)?,
                        region_code,
                        region_name,
                        region_source,
                        latest_listener_status: r.get(13)?,
                        latest_proxy_status: r.get(14)?,
                        latest_latency_ms: r.get(15)?,
                        latest_egress_ip,
                        udp_configured,
                        udp_ok: udp_ok_int.map(|v| v != 0),
                        udp_checked_at,
                        allocated_at: r.get(3)?,
                        reserved_until: r.get(4)?,
                        released_at: r.get(5)?,
                    })
                },
            )
            .optional()
        })
    }

    /// High-performance joined query of all runnable ports with their airport & latest health check for External API.
    pub fn query_runnable_proxies_with_health(&self) -> rusqlite::Result<Vec<RunnableProxyRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT p.port, n.id, n.display_name, n.mihomo_name, n.protocol,
                        s.id, s.short_code, s.name,
                        h.listener_status, h.proxy_status, h.latency_ms,
                        COALESCE(NULLIF(h.egress_ip, ''), n.egress_ip),
                        COALESCE(NULLIF(h.egress_country_code, ''), n.egress_country_code),
                        COALESCE(NULLIF(h.egress_region, ''), n.egress_region),
                        h.checked_at,
                        n.normalized_config,
                        COALESCE(n.udp_ok, h.udp_ok),
                        n.udp_checked_at
                 FROM port_allocations p
                 JOIN nodes n ON p.node_id = n.id
                 JOIN subscriptions s ON n.subscription_id = s.id
                 LEFT JOIN node_health_checks h ON h.id = (
                    SELECT id FROM node_health_checks WHERE node_id = n.id ORDER BY checked_at DESC LIMIT 1
                 )
                 WHERE s.enabled = 1 AND s.deleted_at IS NULL
                   AND n.status = 'ACTIVE' AND n.enabled = 1
                   AND p.status = 'allocated'
                 ORDER BY p.port ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                let protocol: String = r.get(4)?;
                let norm_cfg: String = r.get(15)?;
                let udp_ok_int: Option<i64> = r.get(16)?;
                let udp_configured = infer_node_udp_configured(&protocol, &norm_cfg);
                Ok(RunnableProxyRow {
                    port: r.get(0)?,
                    node_id: r.get(1)?,
                    node_display_name: r.get(2)?,
                    node_mihomo_name: r.get(3)?,
                    protocol,
                    subscription_id: r.get(5)?,
                    subscription_short_code: r.get(6)?,
                    subscription_name: r.get(7)?,
                    latest_listener_status: r.get(8)?,
                    latest_proxy_status: r.get(9)?,
                    latest_latency_ms: r.get(10)?,
                    latest_egress_ip: r.get(11)?,
                    egress_country_code: r.get(12)?,
                    egress_region: r.get(13)?,
                    udp_configured,
                    udp_ok: udp_ok_int.map(|v| v != 0),
                    udp_checked_at: r.get(17)?,
                    latest_checked_at: r.get(14)?,
                })
            })?;
            rows.collect()
        })
    }

    // ================= Sync Runs =================

    pub fn create_sync_run(
        &self,
        subscription_id: Option<&str>,
        trigger_type: &str,
        mode: &str,
    ) -> rusqlite::Result<String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO sync_runs (id, subscription_id, trigger_type, mode, started_at, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'running')",
                params![&id, subscription_id, trigger_type, mode, &now],
            )?;
            Ok(id)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_sync_run(
        &self,
        run_id: &str,
        status: &str,
        source_node_count: i64,
        added_count: i64,
        modified_count: i64,
        renamed_count: i64,
        missing_count: i64,
        recovered_count: i64,
        deleted_count: i64,
        incompatible_count: i64,
        ambiguous_count: i64,
        error_code: Option<&str>,
        error_message_redacted: Option<&str>,
        diff_summary_json: Option<&str>,
        config_revision_id: Option<&str>,
    ) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE sync_runs SET
                    finished_at = ?1, status = ?2, source_node_count = ?3,
                    added_count = ?4, modified_count = ?5, renamed_count = ?6,
                    missing_count = ?7, recovered_count = ?8, deleted_count = ?9,
                    incompatible_count = ?10, ambiguous_count = ?11,
                    error_code = ?12, error_message_redacted = ?13,
                    diff_summary_json = ?14, config_revision_id = ?15
                 WHERE id = ?16",
                params![
                    &now,
                    status,
                    source_node_count,
                    added_count,
                    modified_count,
                    renamed_count,
                    missing_count,
                    recovered_count,
                    deleted_count,
                    incompatible_count,
                    ambiguous_count,
                    error_code,
                    error_message_redacted,
                    diff_summary_json,
                    config_revision_id,
                    run_id,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_sync_run(&self, run_id: &str) -> rusqlite::Result<Option<SyncRunRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT sr.id, sr.subscription_id, s.name, sr.trigger_type, sr.mode,
                        sr.started_at, sr.finished_at, sr.status, sr.source_node_count,
                        sr.added_count, sr.modified_count, sr.renamed_count, sr.missing_count,
                        sr.recovered_count, sr.deleted_count, sr.incompatible_count, sr.ambiguous_count,
                        sr.error_code, sr.error_message_redacted, sr.diff_summary_json, sr.config_revision_id
                 FROM sync_runs sr
                 LEFT JOIN subscriptions s ON sr.subscription_id = s.id
                 WHERE sr.id = ?1",
                params![run_id],
                row_to_sync_run,
            )
            .optional()
        })
    }

    pub fn list_sync_runs(
        &self,
        subscription_id: Option<&str>,
        page: i64,
        page_size: i64,
    ) -> rusqlite::Result<PaginatedResponse<SyncRunRow>> {
        self.with_conn(|conn| {
            let (total, items) = if let Some(sub_id) = subscription_id {
                let total: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM sync_runs WHERE subscription_id = ?1",
                    params![sub_id],
                    |r| r.get(0),
                )?;
                let offset = (page - 1).max(0) * page_size;
                let mut stmt = conn.prepare(
                    "SELECT sr.id, sr.subscription_id, s.name, sr.trigger_type, sr.mode,
                            sr.started_at, sr.finished_at, sr.status, sr.source_node_count,
                            sr.added_count, sr.modified_count, sr.renamed_count, sr.missing_count,
                            sr.recovered_count, sr.deleted_count, sr.incompatible_count, sr.ambiguous_count,
                            sr.error_code, sr.error_message_redacted, sr.diff_summary_json, sr.config_revision_id
                     FROM sync_runs sr
                     LEFT JOIN subscriptions s ON sr.subscription_id = s.id
                     WHERE sr.subscription_id = ?1
                     ORDER BY sr.started_at DESC LIMIT ?2 OFFSET ?3",
                )?;
                let rows = stmt
                    .query_map(params![sub_id, page_size, offset], row_to_sync_run)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                (total, rows)
            } else {
                let total: i64 =
                    conn.query_row("SELECT COUNT(*) FROM sync_runs", [], |r| r.get(0))?;
                let offset = (page - 1).max(0) * page_size;
                let mut stmt = conn.prepare(
                    "SELECT sr.id, sr.subscription_id, s.name, sr.trigger_type, sr.mode,
                            sr.started_at, sr.finished_at, sr.status, sr.source_node_count,
                            sr.added_count, sr.modified_count, sr.renamed_count, sr.missing_count,
                            sr.recovered_count, sr.deleted_count, sr.incompatible_count, sr.ambiguous_count,
                            sr.error_code, sr.error_message_redacted, sr.diff_summary_json, sr.config_revision_id
                     FROM sync_runs sr
                     LEFT JOIN subscriptions s ON sr.subscription_id = s.id
                     ORDER BY sr.started_at DESC LIMIT ?1 OFFSET ?2",
                )?;
                let rows = stmt
                    .query_map(params![page_size, offset], row_to_sync_run)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                (total, rows)
            };

            Ok(PaginatedResponse {
                items,
                total,
                page,
                page_size,
            })
        })
    }

    // ================= Health Checks =================

    pub fn insert_health_check(&self, hc: &NodeHealthCheckRow) -> rusqlite::Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO node_health_checks (
                    id, node_id, checked_at, listener_status, proxy_status,
                    http_ok, socks5_ok, udp_ok, latency_ms, test_target, egress_ip,
                    egress_country_code, egress_region,
                    error_code, error_message_redacted
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    &hc.id,
                    &hc.node_id,
                    &hc.checked_at,
                    &hc.listener_status,
                    &hc.proxy_status,
                    if hc.http_ok { 1 } else { 0 },
                    if hc.socks5_ok { 1 } else { 0 },
                    hc.udp_ok.map(|b| if b { 1i64 } else { 0i64 }),
                    hc.latency_ms,
                    &hc.test_target,
                    &hc.egress_ip,
                    &hc.egress_country_code,
                    &hc.egress_region,
                    &hc.error_code,
                    &hc.error_message_redacted,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_recent_health_checks(&self, node_id: Option<&str>, limit: i64) -> rusqlite::Result<Vec<NodeHealthCheckRow>> {
        self.with_conn(|conn| {
            if let Some(nid) = node_id {
                let mut stmt = conn.prepare(
                    "SELECT id, node_id, checked_at, listener_status, proxy_status,
                            http_ok, socks5_ok, udp_ok, latency_ms, test_target, egress_ip,
                            egress_country_code, egress_region,
                            error_code, error_message_redacted
                     FROM node_health_checks WHERE node_id = ?1 ORDER BY checked_at DESC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![nid, limit], row_to_health_check)?;
                rows.collect()
            } else {
                let mut stmt = conn.prepare(
                    "SELECT id, node_id, checked_at, listener_status, proxy_status,
                            http_ok, socks5_ok, udp_ok, latency_ms, test_target, egress_ip,
                            egress_country_code, egress_region,
                            error_code, error_message_redacted
                     FROM node_health_checks ORDER BY checked_at DESC LIMIT ?1",
                )?;
                let rows = stmt.query_map(params![limit], row_to_health_check)?;
                rows.collect()
            }
        })
    }

    // ================= Config Revisions =================

    pub fn create_config_revision(
        &self,
        config_hash: &str,
        file_path: &str,
        node_count: i64,
        listener_count: i64,
        status: &str,
    ) -> rusqlite::Result<ConfigRevisionRow> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let next_rev: i64 = conn.query_row(
                "SELECT COALESCE(MAX(revision), 0) + 1 FROM config_revisions",
                [],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO config_revisions (
                    id, revision, config_hash, file_path, node_count, listener_count,
                    created_at, status
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    &id,
                    next_rev,
                    config_hash,
                    file_path,
                    node_count,
                    listener_count,
                    &now,
                    status,
                ],
            )?;
            conn.query_row(
                "SELECT id, revision, config_hash, file_path, node_count, listener_count,
                        created_at, applied_at, status, failure_reason
                 FROM config_revisions WHERE id = ?1",
                params![&id],
                row_to_config_revision,
            )
        })
    }

    pub fn update_config_revision_status(
        &self,
        id: &str,
        status: &str,
        applied: bool,
        file_path: Option<&str>,
        failure_reason: Option<&str>,
    ) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let applied_at = if applied { Some(now.as_str()) } else { None };
            conn.execute(
                "UPDATE config_revisions
                 SET status = ?1,
                     applied_at = COALESCE(?2, applied_at),
                     file_path = COALESCE(?3, file_path),
                     failure_reason = ?4
                 WHERE id = ?5",
                params![status, applied_at, file_path, failure_reason, id],
            )?;
            Ok(())
        })
    }

    pub fn get_config_revision(&self, id: &str) -> rusqlite::Result<Option<ConfigRevisionRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT id, revision, config_hash, file_path, node_count, listener_count,
                        created_at, applied_at, status, failure_reason
                 FROM config_revisions WHERE id = ?1",
                params![id],
                row_to_config_revision,
            )
            .optional()
        })
    }

    pub fn list_config_revisions(&self, limit: i64) -> rusqlite::Result<Vec<ConfigRevisionRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, revision, config_hash, file_path, node_count, listener_count,
                        created_at, applied_at, status, failure_reason
                 FROM config_revisions ORDER BY revision DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], row_to_config_revision)?;
            rows.collect()
        })
    }

    // ================= Audit Logs =================

    pub fn record_audit(
        &self,
        actor: &str,
        action: &str,
        target_type: &str,
        target_id: Option<&str>,
        result: &str,
        summary_redacted: &str,
    ) {
        let id = Uuid::new_v4().to_string();
        let req_id = format!("req_{}", Uuid::new_v4().simple());
        let now = Utc::now().to_rfc3339();
        let _ = self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO audit_logs (id, actor, request_id, action, target_type, target_id, result, summary_redacted, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, actor, req_id, action, target_type, target_id, result, summary_redacted, now],
            )?;
            Ok(())
        });
    }

    pub fn list_audit_logs(&self, limit: i64) -> rusqlite::Result<Vec<AuditLogRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, actor, request_id, action, target_type, target_id, result, summary_redacted, created_at
                 FROM audit_logs ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |r| {
                Ok(AuditLogRow {
                    id: r.get(0)?,
                    actor: r.get(1)?,
                    request_id: r.get(2)?,
                    action: r.get(3)?,
                    target_type: r.get(4)?,
                    target_id: r.get(5)?,
                    result: r.get(6)?,
                    summary_redacted: r.get(7)?,
                    created_at: r.get(8)?,
                })
            })?;
            rows.collect()
        })
    }

    pub fn prune_old_records(&self, retention_days: i64) -> rusqlite::Result<(usize, usize)> {
        let cutoff = (Utc::now() - chrono::Duration::days(retention_days.max(1))).to_rfc3339();
        self.with_conn(|conn| {
            let hc = conn.execute(
                "DELETE FROM node_health_checks WHERE checked_at < ?1",
                params![&cutoff],
            )?;
            let au = conn.execute(
                "DELETE FROM audit_logs WHERE created_at < ?1",
                params![&cutoff],
            )?;
            Ok((hc, au))
        })
    }

    // ================= Proxy Groups =================

    pub fn get_node_region_hints(&self) -> rusqlite::Result<NodeRegionHints> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, egress_country_code, egress_region, udp_ok FROM nodes WHERE status != 'DELETED'",
            )?;
            let mut map = HashMap::new();
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<i64>>(3)?.map(|v| v != 0),
                ))
            })?;
            for row in rows {
                let (id, cc, reg, udp_ok) = row?;
                map.insert(id, (cc, reg, udp_ok));
            }
            Ok(map)
        })
    }

    pub fn list_proxy_groups(&self, include_deleted: bool) -> rusqlite::Result<Vec<ProxyGroupRow>> {
        self.with_conn(|conn| {
            let sql = if include_deleted {
                "SELECT id, name, mihomo_name, group_type, enabled, description,
                        filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                        test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                        lazy, max_failed_times, lb_strategy, last_member_count,
                        created_at, updated_at, deleted_at
                 FROM proxy_groups ORDER BY created_at ASC"
            } else {
                "SELECT id, name, mihomo_name, group_type, enabled, description,
                        filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                        test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                        lazy, max_failed_times, lb_strategy, last_member_count,
                        created_at, updated_at, deleted_at
                 FROM proxy_groups WHERE deleted_at IS NULL ORDER BY created_at ASC"
            };
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map([], row_to_proxy_group)?;
            rows.collect()
        })
    }

    pub fn list_enabled_proxy_groups(&self) -> rusqlite::Result<Vec<ProxyGroupRow>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, mihomo_name, group_type, enabled, description,
                        filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                        test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                        lazy, max_failed_times, lb_strategy, last_member_count,
                        created_at, updated_at, deleted_at
                 FROM proxy_groups WHERE deleted_at IS NULL AND enabled = 1 ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map([], row_to_proxy_group)?;
            rows.collect()
        })
    }

    pub fn get_proxy_group(&self, id: &str) -> rusqlite::Result<Option<ProxyGroupRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT id, name, mihomo_name, group_type, enabled, description,
                        filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                        test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                        lazy, max_failed_times, lb_strategy, last_member_count,
                        created_at, updated_at, deleted_at
                 FROM proxy_groups WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                row_to_proxy_group,
            )
            .optional()
        })
    }

    pub fn get_proxy_group_by_name(&self, name: &str) -> rusqlite::Result<Option<ProxyGroupRow>> {
        self.with_conn(|conn| {
            conn.query_row(
                "SELECT id, name, mihomo_name, group_type, enabled, description,
                        filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                        test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                        lazy, max_failed_times, lb_strategy, last_member_count,
                        created_at, updated_at, deleted_at
                 FROM proxy_groups WHERE name = ?1 AND deleted_at IS NULL",
                params![name],
                row_to_proxy_group,
            )
            .optional()
        })
    }

    pub fn insert_proxy_group_in_tx(
        tx: &rusqlite::Transaction<'_>,
        row: &ProxyGroupRow,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT INTO proxy_groups (
                id, name, mihomo_name, group_type, enabled, description,
                filter_json, include_node_ids, exclude_node_ids, priority_node_ids,
                test_url, expected_status, interval_secs, timeout_ms, tolerance_ms,
                lazy, max_failed_times, lb_strategy, last_member_count,
                created_at, updated_at, deleted_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19,
                ?20, ?21, ?22
             )",
            params![
                row.id,
                row.name,
                row.mihomo_name,
                row.group_type,
                if row.enabled { 1 } else { 0 },
                row.description,
                row.filter_json,
                row.include_node_ids,
                row.exclude_node_ids,
                row.priority_node_ids,
                row.test_url,
                row.expected_status,
                row.interval_secs,
                row.timeout_ms,
                row.tolerance_ms,
                if row.lazy { 1 } else { 0 },
                row.max_failed_times,
                row.lb_strategy,
                row.last_member_count,
                row.created_at,
                row.updated_at,
                row.deleted_at,
            ],
        )?;
        Ok(())
    }

    pub fn update_proxy_group_in_tx(
        tx: &rusqlite::Transaction<'_>,
        row: &ProxyGroupRow,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "UPDATE proxy_groups SET
                name = ?1, group_type = ?2, enabled = ?3, description = ?4,
                filter_json = ?5, include_node_ids = ?6, exclude_node_ids = ?7, priority_node_ids = ?8,
                test_url = ?9, expected_status = ?10, interval_secs = ?11, timeout_ms = ?12,
                tolerance_ms = ?13, lazy = ?14, max_failed_times = ?15, lb_strategy = ?16,
                last_member_count = ?17, updated_at = ?18
             WHERE id = ?19",
            params![
                row.name,
                row.group_type,
                if row.enabled { 1 } else { 0 },
                row.description,
                row.filter_json,
                row.include_node_ids,
                row.exclude_node_ids,
                row.priority_node_ids,
                row.test_url,
                row.expected_status,
                row.interval_secs,
                row.timeout_ms,
                row.tolerance_ms,
                if row.lazy { 1 } else { 0 },
                row.max_failed_times,
                row.lb_strategy,
                row.last_member_count,
                row.updated_at,
                row.id,
            ],
        )?;
        Ok(())
    }

    pub fn soft_delete_proxy_group_in_tx(
        tx: &rusqlite::Transaction<'_>,
        id: &str,
        now_str: &str,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "UPDATE proxy_groups SET deleted_at = ?1, enabled = 0, updated_at = ?1 WHERE id = ?2",
            params![now_str, id],
        )?;
        Ok(())
    }

    pub fn update_group_member_counts(&self, counts: &HashMap<String, i64>) -> rusqlite::Result<()> {
        if counts.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            for (gid, count) in counts {
                tx.execute(
                    "UPDATE proxy_groups SET last_member_count = ?1, updated_at = ?2 WHERE id = ?3",
                    params![count, &now, gid],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Loads lightweight routing lookup tables (`mihomo_name -> node/group`, `port -> binding`)
    /// in a single lock acquisition for `ConnectionCollector`'s in-memory metadata cache.
    pub fn load_connection_routing_metadata(&self) -> rusqlite::Result<ConnectionRoutingMetadata> {
        self.with_conn(|conn| {
            let mut nodes_by_mihomo = HashMap::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT n.mihomo_name, n.display_name, s.name, s.short_code
                     FROM nodes n
                     JOIN subscriptions s ON n.subscription_id = s.id",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        NodeRouteMeta {
                            display_name: r.get(1)?,
                            subscription_name: r.get(2)?,
                            subscription_short_code: r.get(3)?,
                        },
                    ))
                })?;
                for row in rows {
                    let (k, v) = row?;
                    nodes_by_mihomo.insert(k, v);
                }
            }

            let mut groups_by_mihomo = HashMap::new();
            {
                let mut stmt = conn.prepare("SELECT mihomo_name, name FROM proxy_groups")?;
                let rows = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (k, v) = row?;
                    groups_by_mihomo.insert(k, v);
                }
            }

            let mut ports = HashMap::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT p.port,
                            n.mihomo_name, n.display_name, s.name,
                            g.mihomo_name, g.name
                     FROM port_allocations p
                     LEFT JOIN nodes n ON p.node_id = n.id
                     LEFT JOIN subscriptions s ON n.subscription_id = s.id
                     LEFT JOIN proxy_groups g ON p.group_id = g.id
                     WHERE p.node_id IS NOT NULL OR p.group_id IS NOT NULL",
                )?;
                let rows = stmt.query_map([], |r| {
                    let port: u16 = r.get(0)?;
                    let node_mihomo: Option<String> = r.get(1)?;
                    let node_display: Option<String> = r.get(2)?;
                    let sub_name: Option<String> = r.get(3)?;
                    let grp_mihomo: Option<String> = r.get(4)?;
                    let grp_name: Option<String> = r.get(5)?;
                    Ok((port, node_mihomo, node_display, sub_name, grp_mihomo, grp_name))
                })?;
                for row in rows {
                    let (port, node_mihomo, node_display, sub_name, grp_mihomo, grp_name) = row?;
                    if let Some(g_name) = grp_name {
                        ports.insert(
                            port,
                            PortRouteMeta {
                                kind: "group".to_string(),
                                label: g_name.clone(),
                                group_name: Some(g_name),
                                group_mihomo_name: grp_mihomo,
                                node_mihomo_name: None,
                                node_display_name: None,
                                subscription_name: None,
                            },
                        );
                    } else if let Some(n_mihomo) = node_mihomo {
                        let label = node_display.clone().unwrap_or_else(|| n_mihomo.clone());
                        ports.insert(
                            port,
                            PortRouteMeta {
                                kind: "node".to_string(),
                                label,
                                group_name: None,
                                group_mihomo_name: None,
                                node_mihomo_name: Some(n_mihomo),
                                node_display_name: node_display,
                                subscription_name: sub_name,
                            },
                        );
                    }
                }
            }

            Ok(ConnectionRoutingMetadata {
                nodes_by_mihomo,
                groups_by_mihomo,
                ports,
            })
        })
    }
}

#[derive(Debug, Clone)]
pub struct NodeRouteMeta {
    pub display_name: String,
    pub subscription_name: String,
    pub subscription_short_code: String,
}

#[derive(Debug, Clone)]
pub struct PortRouteMeta {
    pub kind: String, // "node" | "group"
    pub label: String,
    pub group_name: Option<String>,
    pub group_mihomo_name: Option<String>,
    pub node_mihomo_name: Option<String>,
    pub node_display_name: Option<String>,
    pub subscription_name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionRoutingMetadata {
    pub nodes_by_mihomo: HashMap<String, NodeRouteMeta>,
    pub groups_by_mihomo: HashMap<String, String>,
    pub ports: HashMap<u16, PortRouteMeta>,
}

fn row_to_subscription(r: &Row<'_>) -> rusqlite::Result<SubscriptionRow> {
    Ok(SubscriptionRow {
        id: r.get(0)?,
        short_code: r.get(1)?,
        name: r.get(2)?,
        source_type: r.get(3)?,
        sub_store_ref: r.get(4)?,
        output_format: r.get(5)?,
        static_default_protocol: r.get(6)?,
        enabled: r.get::<_, i64>(7)? != 0,
        sync_interval_minutes: r.get(8)?,
        last_attempt_at: r.get(9)?,
        last_success_at: r.get(10)?,
        last_error_code: r.get(11)?,
        last_error_message: r.get(12)?,
        last_node_count: r.get(13)?,
        created_at: r.get(14)?,
        updated_at: r.get(15)?,
        deleted_at: r.get(16)?,
    })
}

fn row_to_node(r: &Row<'_>) -> rusqlite::Result<NodeRow> {
    Ok(NodeRow {
        id: r.get(0)?,
        subscription_id: r.get(1)?,
        source_node_id: r.get(2)?,
        logical_key: r.get(3)?,
        config_fingerprint: r.get(4)?,
        display_name: r.get(5)?,
        mihomo_name: r.get(6)?,
        protocol: r.get(7)?,
        server: r.get(8)?,
        server_port: r.get(9)?,
        normalized_config: r.get(10)?,
        incompatible_reason: r.get(11)?,
        status: r.get(12)?,
        enabled: r.get::<_, i64>(13)? != 0,
        first_seen_at: r.get(14)?,
        last_seen_at: r.get(15)?,
        missing_since: r.get(16)?,
        deleted_at: r.get(17)?,
        created_at: r.get(18)?,
        updated_at: r.get(19)?,
    })
}

fn row_to_port_alloc(r: &Row<'_>) -> rusqlite::Result<PortAllocationRow> {
    Ok(PortAllocationRow {
        port: r.get(0)?,
        node_id: r.get(1)?,
        group_id: r.get(2)?,
        status: r.get(3)?,
        allocated_at: r.get(4)?,
        reserved_until: r.get(5)?,
        released_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

fn row_to_proxy_group(r: &Row<'_>) -> rusqlite::Result<ProxyGroupRow> {
    Ok(ProxyGroupRow {
        id: r.get(0)?,
        name: r.get(1)?,
        mihomo_name: r.get(2)?,
        group_type: r.get(3)?,
        enabled: r.get::<_, i64>(4)? != 0,
        description: r.get(5)?,
        filter_json: r.get(6)?,
        include_node_ids: r.get(7)?,
        exclude_node_ids: r.get(8)?,
        priority_node_ids: r.get(9)?,
        test_url: r.get(10)?,
        expected_status: r.get(11)?,
        interval_secs: r.get(12)?,
        timeout_ms: r.get(13)?,
        tolerance_ms: r.get(14)?,
        lazy: r.get::<_, i64>(15)? != 0,
        max_failed_times: r.get(16)?,
        lb_strategy: r.get(17)?,
        last_member_count: r.get(18)?,
        created_at: r.get(19)?,
        updated_at: r.get(20)?,
        deleted_at: r.get(21)?,
    })
}

fn row_to_sync_run(r: &Row<'_>) -> rusqlite::Result<SyncRunRow> {
    Ok(SyncRunRow {
        id: r.get(0)?,
        subscription_id: r.get(1)?,
        subscription_name: r.get(2)?,
        trigger_type: r.get(3)?,
        mode: r.get(4)?,
        started_at: r.get(5)?,
        finished_at: r.get(6)?,
        status: r.get(7)?,
        source_node_count: r.get(8)?,
        added_count: r.get(9)?,
        modified_count: r.get(10)?,
        renamed_count: r.get(11)?,
        missing_count: r.get(12)?,
        recovered_count: r.get(13)?,
        deleted_count: r.get(14)?,
        incompatible_count: r.get(15)?,
        ambiguous_count: r.get(16)?,
        error_code: r.get(17)?,
        error_message_redacted: r.get(18)?,
        diff_summary_json: r.get(19)?,
        config_revision_id: r.get(20)?,
    })
}

fn row_to_health_check(r: &Row<'_>) -> rusqlite::Result<NodeHealthCheckRow> {
    let udp_ok_int: Option<i64> = r.get(7)?;
    Ok(NodeHealthCheckRow {
        id: r.get(0)?,
        node_id: r.get(1)?,
        checked_at: r.get(2)?,
        listener_status: r.get(3)?,
        proxy_status: r.get(4)?,
        http_ok: r.get::<_, i64>(5)? != 0,
        socks5_ok: r.get::<_, i64>(6)? != 0,
        udp_ok: udp_ok_int.map(|v| v != 0),
        latency_ms: r.get(8)?,
        test_target: r.get(9)?,
        egress_ip: r.get(10)?,
        egress_country_code: r.get(11)?,
        egress_region: r.get(12)?,
        error_code: r.get(13)?,
        error_message_redacted: r.get(14)?,
    })
}

fn row_to_config_revision(r: &Row<'_>) -> rusqlite::Result<ConfigRevisionRow> {
    Ok(ConfigRevisionRow {
        id: r.get(0)?,
        revision: r.get(1)?,
        config_hash: r.get(2)?,
        file_path: r.get(3)?,
        node_count: r.get(4)?,
        listener_count: r.get(5)?,
        created_at: r.get(6)?,
        applied_at: r.get(7)?,
        status: r.get(8)?,
        failure_reason: r.get(9)?,
    })
}
