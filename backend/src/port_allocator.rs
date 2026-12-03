use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::SystemSettings;
use chrono::{Duration, Utc};
use rusqlite::{params, Transaction};
use std::collections::{HashMap, HashSet};
use std::net::TcpListener;

#[derive(Debug, Clone)]
pub struct StagedPortPlan {
    /// node_id -> port (includes both existing ports kept/reactivated and newly assigned ports)
    pub node_ports: HashMap<String, u16>,
    /// Externally occupied OS ports discovered while scanning pool
    pub os_conflict_ports: Vec<u16>,
}

pub struct PortAllocator;

impl PortAllocator {
    /// Checks if a local TCP port can be bound on the configured listen IP (and 127.0.0.1).
    pub fn is_port_free_on_os(listen_ip: &str, port: u16) -> bool {
        let bind_ok = if let Ok(ip) = listen_ip.parse::<std::net::IpAddr>() {
            TcpListener::bind((ip, port)).is_ok()
        } else {
            TcpListener::bind((listen_ip, port)).is_ok()
        };
        if !bind_ok {
            return false;
        }
        if listen_ip != "127.0.0.1" && listen_ip != "0.0.0.0" && listen_ip != "::" && listen_ip != "::1" {
            // Also verify loopback isn't colliding if needed
            let _ = TcpListener::bind(("127.0.0.1", port));
        }
        true
    }

    /// Allocates a stable port for a node if it doesn't already have one.
    /// `owned_running_ports` are ports currently bound by our own Mihomo instance.
    pub fn ensure_port_for_node(
        db: &Database,
        settings: &SystemSettings,
        node_id: &str,
        owned_running_ports: &HashSet<u16>,
    ) -> AppResult<u16> {
        if let Some(existing) = db.get_port_for_node(node_id)? {
            let now = Utc::now().to_rfc3339();
            if existing.status != "allocated" {
                db.with_conn(|conn| {
                    conn.execute(
                        "UPDATE port_allocations SET status = 'allocated', reserved_until = NULL, released_at = NULL, updated_at = ?1 WHERE port = ?2",
                        params![&now, existing.port],
                    )?;
                    Ok(())
                })?;
            }
            return Ok(existing.port);
        }

        let all = db.list_all_port_allocations()?;
        let mut unavailable: HashSet<u16> = HashSet::new();
        for row in &all {
            if row.status != "free" {
                unavailable.insert(row.port);
            }
        }

        let start = settings.port_pool_start;
        let end = settings.port_pool_end;
        let now = Utc::now().to_rfc3339();

        for port in start..=end {
            if unavailable.contains(&port) {
                continue;
            }
            // Check OS port occupancy unless already owned by our Mihomo
            if !owned_running_ports.contains(&port) && !Self::is_port_free_on_os(&settings.listen_ip, port) {
                // Record external conflict and move on — never silently steal or bind conflicted port
                let _ = db.with_conn(|conn| {
                    conn.execute(
                        "INSERT INTO port_allocations (port, node_id, status, updated_at)
                         VALUES (?1, NULL, 'conflict', ?2)
                         ON CONFLICT(port) DO UPDATE SET status = 'conflict', updated_at = excluded.updated_at",
                        params![port, &now],
                    )?;
                    Ok(())
                });
                continue;
            }

            db.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO port_allocations (port, node_id, status, allocated_at, reserved_until, released_at, updated_at)
                     VALUES (?1, ?2, 'allocated', ?3, NULL, NULL, ?3)
                     ON CONFLICT(port) DO UPDATE SET
                        node_id = excluded.node_id,
                        status = 'allocated',
                        allocated_at = excluded.allocated_at,
                        reserved_until = NULL,
                        released_at = NULL,
                        updated_at = excluded.updated_at",
                    params![port, node_id, &now],
                )?;
                Ok(())
            })?;
            return Ok(port);
        }

        Err(AppError::conflict(
            "PORT_POOL_EXHAUSTED",
            format!("端口池 {}-{} 已耗尽，无法为节点分配新端口", start, end),
        ))
    }

    /// Marks a missing node's port as `reserved` during the grace period so it is never reused prematurely.
    pub fn reserve_port_for_missing_node(
        db: &Database,
        node_id: &str,
        grace_hours: i64,
    ) -> rusqlite::Result<()> {
        let now = Utc::now();
        let until = (now + Duration::hours(grace_hours.max(1))).to_rfc3339();
        let now_str = now.to_rfc3339();
        db.with_conn(|conn| {
            conn.execute(
                "UPDATE port_allocations
                 SET status = 'reserved', reserved_until = ?1, updated_at = ?2
                 WHERE node_id = ?3 AND status = 'allocated'",
                params![until, now_str, node_id],
            )?;
            Ok(())
        })
    }

    /// Releases a deleted node's port back to `free` after grace period expiration.
    pub fn release_port_for_deleted_node(db: &Database, node_id: &str) -> rusqlite::Result<()> {
        let now = Utc::now().to_rfc3339();
        db.with_conn(|conn| {
            conn.execute(
                "UPDATE port_allocations
                 SET node_id = NULL, status = 'free', reserved_until = NULL, released_at = ?1, updated_at = ?1
                 WHERE node_id = ?2",
                params![now, node_id],
            )?;
            Ok(())
        })
    }

    /// Plans port assignments purely in memory without mutating SQLite.
    /// Existing nodes keep their current port (including recovering reserved ports).
    /// New nodes receive free ports from the pool skipping DB-used, `extra_reserved_ports`, and OS-occupied ports.
    pub fn plan_ports_in_memory(
        db: &Database,
        settings: &SystemSettings,
        need_port_node_ids: &[String],
        owned_running_ports: &HashSet<u16>,
        extra_reserved_ports: &mut HashSet<u16>,
    ) -> AppResult<StagedPortPlan> {
        let all = db.list_all_port_allocations()?;
        let mut by_node: HashMap<String, u16> = HashMap::new();
        let mut unavailable: HashSet<u16> = extra_reserved_ports.clone();
        for row in &all {
            if let Some(ref nid) = row.node_id {
                by_node.insert(nid.clone(), row.port);
            }
            if row.status != "free" {
                unavailable.insert(row.port);
            }
        }

        let mut node_ports: HashMap<String, u16> = HashMap::new();
        let mut os_conflict_ports: Vec<u16> = Vec::new();
        let start = settings.port_pool_start as u32;
        let end = settings.port_pool_end as u32;
        let mut cursor = start;

        for nid in need_port_node_ids {
            if let Some(&existing_port) = by_node.get(nid) {
                node_ports.insert(nid.clone(), existing_port);
                unavailable.insert(existing_port);
                extra_reserved_ports.insert(existing_port);
                continue;
            }

            let mut assigned = None;
            while cursor <= end {
                let port = cursor as u16;
                cursor += 1;
                if unavailable.contains(&port) {
                    continue;
                }
                if !owned_running_ports.contains(&port)
                    && !Self::is_port_free_on_os(&settings.listen_ip, port)
                {
                    os_conflict_ports.push(port);
                    unavailable.insert(port);
                    continue;
                }
                unavailable.insert(port);
                extra_reserved_ports.insert(port);
                assigned = Some(port);
                break;
            }

            let Some(port) = assigned else {
                return Err(AppError::conflict(
                    "PORT_POOL_EXHAUSTED",
                    format!("端口池 {}-{} 已耗尽，无法为节点分配新端口", start, end),
                ));
            };
            node_ports.insert(nid.clone(), port);
        }

        Ok(StagedPortPlan {
            node_ports,
            os_conflict_ports,
        })
    }

    /// Commits planned port allocations/reservations/releases/conflicts inside an existing SQLite transaction.
    pub fn commit_port_plan_in_tx(
        tx: &Transaction<'_>,
        allocated_node_ports: &HashMap<String, u16>,
        missing_node_ids: &[String],
        deleted_node_ids: &[String],
        os_conflict_ports: &[u16],
        grace_hours: i64,
        now_str: &str,
    ) -> rusqlite::Result<()> {
        for &port in os_conflict_ports {
            tx.execute(
                "INSERT INTO port_allocations (port, node_id, status, updated_at)
                 VALUES (?1, NULL, 'conflict', ?2)
                 ON CONFLICT(port) DO UPDATE SET status = 'conflict', updated_at = excluded.updated_at",
                params![port, now_str],
            )?;
        }

        for nid in deleted_node_ids {
            tx.execute(
                "UPDATE port_allocations
                 SET node_id = NULL, status = 'free', reserved_until = NULL, released_at = ?1, updated_at = ?1
                 WHERE node_id = ?2",
                params![now_str, nid],
            )?;
        }

        let until = (Utc::now() + Duration::hours(grace_hours.max(1))).to_rfc3339();
        for nid in missing_node_ids {
            tx.execute(
                "UPDATE port_allocations
                 SET status = 'reserved', reserved_until = ?1, updated_at = ?2
                 WHERE node_id = ?3 AND status = 'allocated'",
                params![&until, now_str, nid],
            )?;
        }

        for (nid, &port) in allocated_node_ports {
            tx.execute(
                "INSERT INTO port_allocations (port, node_id, status, allocated_at, reserved_until, released_at, updated_at)
                 VALUES (?1, ?2, 'allocated', ?3, NULL, NULL, ?3)
                 ON CONFLICT(port) DO UPDATE SET
                    node_id = excluded.node_id,
                    status = 'allocated',
                    allocated_at = COALESCE(port_allocations.allocated_at, excluded.allocated_at),
                    reserved_until = NULL,
                    released_at = NULL,
                    updated_at = excluded.updated_at",
                params![port, nid, now_str],
            )?;
        }
        Ok(())
    }

    /// Validates a manual port reassignment without mutating SQLite, returning the bound node_id.
    pub fn validate_reassign_port(
        db: &Database,
        settings: &SystemSettings,
        old_port: u16,
        new_port: u16,
        owned_running_ports: &HashSet<u16>,
    ) -> AppResult<String> {
        if new_port < settings.port_pool_start || new_port > settings.port_pool_end {
            return Err(AppError::bad_request(
                "PORT_OUT_OF_RANGE",
                format!(
                    "目标端口 {} 不在配置的端口池 {}-{} 内",
                    new_port, settings.port_pool_start, settings.port_pool_end
                ),
            ));
        }
        if old_port == new_port {
            return Err(AppError::bad_request("SAME_PORT", "新旧端口相同"));
        }

        let old_alloc = db
            .get_port_allocation(old_port)?
            .ok_or_else(|| AppError::not_found("PORT_NOT_FOUND", "源端口不存在"))?;
        let node_id = old_alloc
            .node_id
            .ok_or_else(|| AppError::bad_request("PORT_UNBOUND", "源端口未绑定任何节点"))?;

        if let Some(target) = db.get_port_allocation(new_port)? {
            if target.status != "free" {
                return Err(AppError::conflict(
                    "PORT_ALREADY_USED",
                    format!("目标端口 {} 当前状态为 {}，无法重分配", new_port, target.status),
                ));
            }
        }

        if !owned_running_ports.contains(&new_port)
            && !Self::is_port_free_on_os(&settings.listen_ip, new_port)
        {
            return Err(AppError::conflict(
                "PORT_OCCUPIED_BY_OS",
                format!("目标端口 {} 已被本机其他进程占用", new_port),
            ));
        }

        Ok(node_id)
    }

    /// Admin manual port reassignment with strict range & conflict verification.
    pub fn reassign_port(
        db: &Database,
        settings: &SystemSettings,
        old_port: u16,
        new_port: u16,
        owned_running_ports: &HashSet<u16>,
    ) -> AppResult<String> {
        let node_id =
            Self::validate_reassign_port(db, settings, old_port, new_port, owned_running_ports)?;

        let now = Utc::now().to_rfc3339();
        db.with_conn(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE port_allocations SET node_id = NULL, status = 'free', released_at = ?1, updated_at = ?1 WHERE port = ?2",
                params![&now, old_port],
            )?;
            tx.execute(
                "INSERT INTO port_allocations (port, node_id, status, allocated_at, reserved_until, released_at, updated_at)
                 VALUES (?1, ?2, 'allocated', ?3, NULL, NULL, ?3)
                 ON CONFLICT(port) DO UPDATE SET
                    node_id = excluded.node_id,
                    status = 'allocated',
                    allocated_at = excluded.allocated_at,
                    reserved_until = NULL,
                    released_at = NULL,
                    updated_at = excluded.updated_at",
                params![new_port, &node_id, &now],
            )?;
            tx.commit()?;
            Ok(())
        })?;

        Ok(node_id)
    }

    /// Checks whether any port planned for listeners is occupied by an external process.
    pub fn check_external_conflicts(
        listen_ip: &str,
        planned_ports: &[u16],
        owned_running_ports: &HashSet<u16>,
    ) -> Vec<u16> {
        let mut conflicts = Vec::new();
        for &port in planned_ports {
            if owned_running_ports.contains(&port) {
                continue;
            }
            if !Self::is_port_free_on_os(listen_ip, port) {
                conflicts.push(port);
            }
        }
        conflicts
    }

    /// Plans a port for a proxy group purely in memory without mutating SQLite.
    /// Uses the dedicated group port pool (`group_port_pool_start..=group_port_pool_end`) when `requested_port` is None.
    pub fn plan_group_port(
        db: &Database,
        settings: &SystemSettings,
        existing_port: Option<u16>,
        requested_port: Option<u16>,
        owned_running_ports: &HashSet<u16>,
    ) -> AppResult<u16> {
        if let Some(req_port) = requested_port {
            if req_port < 1024 {
                return Err(AppError::bad_request(
                    "GROUP_INVALID_PARAM",
                    "指定端口必须在 1024 到 65535 之间",
                ));
            }
            if existing_port == Some(req_port) {
                return Ok(req_port);
            }
            if let Some(alloc) = db.get_port_allocation(req_port)? {
                if alloc.status != "free" {
                    return Err(AppError::conflict(
                        "GROUP_PORT_UNAVAILABLE",
                        format!("指定端口 {} 已被占用（当前状态: {}）", req_port, alloc.status),
                    ));
                }
            }
            if !owned_running_ports.contains(&req_port)
                && !Self::is_port_free_on_os(&settings.listen_ip, req_port)
            {
                return Err(AppError::conflict(
                    "GROUP_PORT_UNAVAILABLE",
                    format!("指定端口 {} 已被本机其他进程占用", req_port),
                ));
            }
            return Ok(req_port);
        }

        if let Some(p) = existing_port {
            return Ok(p);
        }

        let all = db.list_all_port_allocations()?;
        let mut unavailable: HashSet<u16> = HashSet::new();
        for row in &all {
            if row.status != "free" {
                unavailable.insert(row.port);
            }
        }

        let start = settings.group_port_pool_start;
        let end = settings.group_port_pool_end;
        for port in start..=end {
            if unavailable.contains(&port) {
                continue;
            }
            if !owned_running_ports.contains(&port)
                && !Self::is_port_free_on_os(&settings.listen_ip, port)
            {
                continue;
            }
            return Ok(port);
        }

        Err(AppError::conflict(
            "PORT_POOL_EXHAUSTED",
            format!("分组端口池 {}-{} 已耗尽，无法分配新端口", start, end),
        ))
    }

    /// Commits a group's port allocation inside an existing SQLite transaction.
    pub fn commit_group_port_in_tx(
        tx: &Transaction<'_>,
        group_id: &str,
        old_port: Option<u16>,
        new_port: u16,
        now_str: &str,
    ) -> rusqlite::Result<()> {
        if let Some(old_p) = old_port {
            if old_p != new_port {
                tx.execute(
                    "UPDATE port_allocations
                     SET group_id = NULL, status = 'free', reserved_until = NULL, released_at = ?1, updated_at = ?1
                     WHERE port = ?2 AND group_id = ?3",
                    params![now_str, old_p, group_id],
                )?;
            }
        }
        tx.execute(
            "INSERT INTO port_allocations (port, node_id, group_id, status, allocated_at, reserved_until, released_at, updated_at)
             VALUES (?1, NULL, ?2, 'allocated', ?3, NULL, NULL, ?3)
             ON CONFLICT(port) DO UPDATE SET
                node_id = NULL,
                group_id = excluded.group_id,
                status = 'allocated',
                allocated_at = COALESCE(port_allocations.allocated_at, excluded.allocated_at),
                reserved_until = NULL,
                released_at = NULL,
                updated_at = excluded.updated_at",
            params![new_port, group_id, now_str],
        )?;
        Ok(())
    }

    /// Releases a deleted group's port back to `free` inside an existing SQLite transaction.
    pub fn release_group_port_in_tx(
        tx: &Transaction<'_>,
        group_id: &str,
        now_str: &str,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "UPDATE port_allocations
             SET group_id = NULL, status = 'free', reserved_until = NULL, released_at = ?1, updated_at = ?1
             WHERE group_id = ?2",
            params![now_str, group_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CreateSubscriptionReq, SystemSettings};
    use tempfile::TempDir;

    fn test_settings(start: u16, end: u16) -> SystemSettings {
        SystemSettings {
            port_pool_start: start,
            port_pool_end: end,
            group_port_pool_start: 30000,
            group_port_pool_end: 30999,
            delete_grace_hours: 72,
            default_sync_interval_minutes: 360,
            listen_ip: "127.0.0.1".to_string(),
            lan_ip: "127.0.0.1".to_string(),
            proxy_auth_enabled: false,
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

    #[test]
    fn test_port_allocation_conflict_and_reclaim() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("t.db"), "127.0.0.1").unwrap();
        let sub = db
            .create_subscription(&CreateSubscriptionReq {
                name: "TestSub".into(),
                sub_store_ref: "https://example.com/sub".into(),
                source_type: None,
                output_format: "mihomo".into(),
                static_default_protocol: "http".into(),
                enabled: true,
                sync_interval_minutes: 360,
            })
            .unwrap();

        // Insert 2 dummy nodes
        let now = Utc::now().to_rfc3339();
        db.with_conn(|conn| {
            for idx in 1..=2 {
                conn.execute(
                    "INSERT INTO nodes (id, subscription_id, logical_key, config_fingerprint, display_name, mihomo_name, protocol, server, server_port, normalized_config, status, enabled, first_seen_at, last_seen_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'ss', '1.1.1.1', 443, '{}', 'ACTIVE', 1, ?7, ?7, ?7, ?7)",
                    params![format!("node_{}", idx), &sub.id, format!("lk_{}", idx), format!("fp_{}", idx), format!("N{}", idx), format!("A01__N{}__{}", idx, idx), &now],
                )?;
            }
            Ok(())
        }).unwrap();

        // Occupy a port to force conflict detection
        let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
        let occ_port = occupied.local_addr().unwrap().port();
        let settings = test_settings(occ_port, occ_port.saturating_add(5));
        let owned = HashSet::new();

        let p1 = PortAllocator::ensure_port_for_node(&db, &settings, "node_1", &owned).unwrap();
        assert_ne!(p1, occ_port, "must skip externally occupied port");
        assert_eq!(db.get_port_allocation(occ_port).unwrap().unwrap().status, "conflict");

        // Calling again returns the exact same stable port
        let p1_again = PortAllocator::ensure_port_for_node(&db, &settings, "node_1", &owned).unwrap();
        assert_eq!(p1, p1_again);

        // Reserve then release -> port becomes free for reuse
        PortAllocator::reserve_port_for_missing_node(&db, "node_1", 72).unwrap();
        assert_eq!(db.get_port_allocation(p1).unwrap().unwrap().status, "reserved");
        PortAllocator::release_port_for_deleted_node(&db, "node_1").unwrap();
        assert_eq!(db.get_port_allocation(p1).unwrap().unwrap().status, "free");

        let p2 = PortAllocator::ensure_port_for_node(&db, &settings, "node_2", &owned).unwrap();
        assert_eq!(p2, p1, "released port should be reusable after grace deletion");
    }

    #[test]
    fn test_is_port_free_on_os_supports_ipv6() {
        let sock = TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, 0)).unwrap();
        let busy_port = sock.local_addr().unwrap().port();
        assert!(!PortAllocator::is_port_free_on_os("::1", busy_port));
        drop(sock);
        assert!(PortAllocator::is_port_free_on_os("::1", busy_port));
    }

    #[test]
    fn test_group_port_allocation_conflict_release_and_node_avoidance() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("g.db"), "127.0.0.1").unwrap();
        let mut settings = test_settings(31200, 31205);
        settings.group_port_pool_start = 31300;
        settings.group_port_pool_end = 31305;
        let owned = HashSet::new();
        let now = Utc::now().to_rfc3339();

        // Auto-allocate from dedicated group pool
        let g1_port = PortAllocator::plan_group_port(&db, &settings, None, None, &owned).unwrap();
        assert!((31300..=31305).contains(&g1_port));

        db.with_conn(|conn| {
            let tx = conn.transaction()?;
            PortAllocator::commit_group_port_in_tx(&tx, "grp_1", None, g1_port, &now)?;
            tx.commit()?;
            Ok(())
        })
        .unwrap();

        // Requesting the same port for another group fails with GROUP_PORT_UNAVAILABLE
        let dup_err =
            PortAllocator::plan_group_port(&db, &settings, None, Some(g1_port), &owned).unwrap_err();
        match dup_err {
            AppError::Api { code, .. } => assert_eq!(code, "GROUP_PORT_UNAVAILABLE"),
            other => panic!("unexpected error: {:?}", other),
        }

        // Next auto-allocated group port is distinct
        let g2_port = PortAllocator::plan_group_port(&db, &settings, None, None, &owned).unwrap();
        assert_ne!(g2_port, g1_port);

        // Node allocation avoids ports already allocated to groups even if ranges overlap
        let mut overlap_settings = settings.clone();
        overlap_settings.port_pool_start = g1_port;
        overlap_settings.port_pool_end = g1_port + 2;
        let mut extra = HashSet::new();
        let plan = PortAllocator::plan_ports_in_memory(
            &db,
            &overlap_settings,
            &["n1".to_string()],
            &owned,
            &mut extra,
        )
        .unwrap();
        assert_ne!(plan.node_ports["n1"], g1_port);

        // Releasing group port frees it for reuse
        db.with_conn(|conn| {
            let tx = conn.transaction()?;
            PortAllocator::release_group_port_in_tx(&tx, "grp_1", &now)?;
            tx.commit()?;
            Ok(())
        })
        .unwrap();
        assert_eq!(db.get_port_allocation(g1_port).unwrap().unwrap().status, "free");
        let reused = PortAllocator::plan_group_port(&db, &settings, None, None, &owned).unwrap();
        assert_eq!(reused, g1_port);
    }
}
