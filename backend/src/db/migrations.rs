use chrono::Utc;
use rusqlite::Connection;

pub fn run_migrations(conn: &Connection, detected_lan_ip: &str) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS subscriptions (
            id TEXT PRIMARY KEY,
            short_code TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            source_type TEXT NOT NULL DEFAULT 'direct_yaml',
            sub_store_ref TEXT NOT NULL,
            output_format TEXT NOT NULL DEFAULT 'mihomo',
            enabled INTEGER NOT NULL DEFAULT 1,
            sync_interval_minutes INTEGER NOT NULL DEFAULT 360,
            last_attempt_at TEXT NULL,
            last_success_at TEXT NULL,
            last_error_code TEXT NULL,
            last_error_message TEXT NULL,
            last_node_count INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS nodes (
            id TEXT PRIMARY KEY,
            subscription_id TEXT NOT NULL REFERENCES subscriptions(id),
            source_node_id TEXT NULL,
            logical_key TEXT NOT NULL,
            config_fingerprint TEXT NOT NULL,
            display_name TEXT NOT NULL,
            mihomo_name TEXT NOT NULL UNIQUE,
            protocol TEXT NOT NULL,
            server TEXT NOT NULL,
            server_port INTEGER NOT NULL,
            normalized_config TEXT NOT NULL,
            incompatible_reason TEXT NULL,
            status TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            first_seen_at TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            missing_since TEXT NULL,
            deleted_at TEXT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE(subscription_id, logical_key)
        );

        CREATE INDEX IF NOT EXISTS idx_nodes_sub_status ON nodes(subscription_id, status);
        CREATE INDEX IF NOT EXISTS idx_nodes_runnable ON nodes(status, enabled, subscription_id);
        CREATE INDEX IF NOT EXISTS idx_nodes_fingerprint ON nodes(subscription_id, config_fingerprint);

        CREATE TABLE IF NOT EXISTS node_history (
            id TEXT PRIMARY KEY,
            node_id TEXT NOT NULL REFERENCES nodes(id),
            sync_run_id TEXT NULL,
            event_type TEXT NOT NULL,
            old_status TEXT NULL,
            new_status TEXT NULL,
            old_display_name TEXT NULL,
            new_display_name TEXT NULL,
            old_fingerprint TEXT NULL,
            new_fingerprint TEXT NULL,
            details_redacted TEXT NULL,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_node_history_node_id ON node_history(node_id, created_at DESC);

        CREATE TABLE IF NOT EXISTS port_allocations (
            port INTEGER PRIMARY KEY,
            node_id TEXT NULL UNIQUE REFERENCES nodes(id),
            status TEXT NOT NULL,
            allocated_at TEXT NULL,
            reserved_until TEXT NULL,
            released_at TEXT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_port_alloc_status ON port_allocations(status);

        CREATE TABLE IF NOT EXISTS sync_runs (
            id TEXT PRIMARY KEY,
            subscription_id TEXT NULL REFERENCES subscriptions(id),
            trigger_type TEXT NOT NULL,
            mode TEXT NOT NULL DEFAULT 'apply',
            started_at TEXT NOT NULL,
            finished_at TEXT NULL,
            status TEXT NOT NULL,
            source_node_count INTEGER NOT NULL DEFAULT 0,
            added_count INTEGER NOT NULL DEFAULT 0,
            modified_count INTEGER NOT NULL DEFAULT 0,
            renamed_count INTEGER NOT NULL DEFAULT 0,
            missing_count INTEGER NOT NULL DEFAULT 0,
            recovered_count INTEGER NOT NULL DEFAULT 0,
            deleted_count INTEGER NOT NULL DEFAULT 0,
            incompatible_count INTEGER NOT NULL DEFAULT 0,
            ambiguous_count INTEGER NOT NULL DEFAULT 0,
            error_code TEXT NULL,
            error_message_redacted TEXT NULL,
            diff_summary_json TEXT NULL,
            config_revision_id TEXT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_sync_runs_started ON sync_runs(started_at DESC);
        CREATE INDEX IF NOT EXISTS idx_sync_runs_sub ON sync_runs(subscription_id, started_at DESC);

        CREATE TABLE IF NOT EXISTS node_health_checks (
            id TEXT PRIMARY KEY,
            node_id TEXT NOT NULL REFERENCES nodes(id),
            checked_at TEXT NOT NULL,
            listener_status TEXT NOT NULL,
            proxy_status TEXT NOT NULL,
            http_ok INTEGER NOT NULL DEFAULT 0,
            socks5_ok INTEGER NOT NULL DEFAULT 0,
            latency_ms INTEGER NULL,
            test_target TEXT NOT NULL,
            egress_ip TEXT NULL,
            error_code TEXT NULL,
            error_message_redacted TEXT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_health_node_time ON node_health_checks(node_id, checked_at DESC);

        CREATE TABLE IF NOT EXISTS config_revisions (
            id TEXT PRIMARY KEY,
            revision INTEGER NOT NULL UNIQUE,
            config_hash TEXT NOT NULL,
            file_path TEXT NOT NULL,
            node_count INTEGER NOT NULL DEFAULT 0,
            listener_count INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            applied_at TEXT NULL,
            status TEXT NOT NULL,
            failure_reason TEXT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_config_revisions_rev ON config_revisions(revision DESC);

        CREATE TABLE IF NOT EXISTS audit_logs (
            id TEXT PRIMARY KEY,
            actor TEXT NOT NULL,
            request_id TEXT NOT NULL,
            action TEXT NOT NULL,
            target_type TEXT NOT NULL,
            target_id TEXT NULL,
            result TEXT NOT NULL,
            summary_redacted TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_audit_logs_time ON audit_logs(created_at DESC);

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        ",
    )?;

    let now = Utc::now().to_rfc3339();
    let defaults = [
        ("port_pool_start", "20000"),
        ("port_pool_end", "29999"),
        ("group_port_pool_start", "30000"),
        ("group_port_pool_end", "30999"),
        ("delete_grace_hours", "72"),
        ("default_sync_interval_minutes", "360"),
        ("listen_ip", "0.0.0.0"),
        ("lan_ip", detected_lan_ip),
        ("proxy_auth_enabled", "false"),
        ("bypass_private_network", "false"),
        ("external_api_enabled", "true"),
        (
            "external_api_ip_whitelist",
            crate::net_acl::DEFAULT_EXTERNAL_IP_WHITELIST,
        ),
        ("external_api_cooldown_base_secs", "60"),
        ("external_api_cooldown_max_secs", "1800"),
        ("external_api_failure_threshold", "1"),
        ("external_api_expose_proxy_credentials", "false"),
        ("health_check_interval_minutes", "30"),
        ("health_check_target", "http://cp.cloudflare.com/generate_204"),
        ("drop_protection_threshold_pct", "50"),
        ("sub_store_base_url", "http://127.0.0.1:3001"),
        ("log_retention_days", "30"),
        ("backup_keep_count", "20"),
        ("system_state", "healthy"),
        ("connection_log_enabled", "true"),
        ("connection_log_retention_days", "7"),
        ("connection_log_max_rows", "500000"),
        ("connection_log_sample_interval_ms", "1000"),
        ("connection_log_ignore_internal", "true"),
    ];
    for (k, v) in defaults {
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![k, v, &now],
        )?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (1, ?1)",
        rusqlite::params![&now],
    )?;

    // Migration v2: persist node egress public IP & GeoIP region info
    ensure_column(conn, "nodes", "egress_ip", "TEXT NULL")?;
    ensure_column(conn, "nodes", "egress_country_code", "TEXT NULL")?;
    ensure_column(conn, "nodes", "egress_region", "TEXT NULL")?;
    ensure_column(conn, "nodes", "egress_checked_at", "TEXT NULL")?;
    ensure_column(conn, "node_health_checks", "egress_country_code", "TEXT NULL")?;
    ensure_column(conn, "node_health_checks", "egress_region", "TEXT NULL")?;

    let v2_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 2",
        [],
        |r| r.get(0),
    )?;
    if v2_applied == 0 {
        // Backfill latest known egress_ip from historical node_health_checks
        conn.execute(
            "UPDATE nodes
             SET egress_ip = (
                    SELECT h.egress_ip FROM node_health_checks h
                    WHERE h.node_id = nodes.id AND h.egress_ip IS NOT NULL AND h.egress_ip != ''
                    ORDER BY h.checked_at DESC LIMIT 1
                 ),
                 egress_checked_at = (
                    SELECT h.checked_at FROM node_health_checks h
                    WHERE h.node_id = nodes.id AND h.egress_ip IS NOT NULL AND h.egress_ip != ''
                    ORDER BY h.checked_at DESC LIMIT 1
                 )
             WHERE egress_ip IS NULL",
            [],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (2, ?1)",
            rusqlite::params![&now],
        )?;
    }

    // Migration v3: proxy groups (url-test / fallback / load-balance) & group port allocations
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS proxy_groups (
            id                TEXT PRIMARY KEY,
            name              TEXT NOT NULL,
            mihomo_name       TEXT NOT NULL UNIQUE,
            group_type        TEXT NOT NULL,
            enabled           INTEGER NOT NULL DEFAULT 1,
            description       TEXT NULL,
            filter_json       TEXT NOT NULL,
            include_node_ids  TEXT NOT NULL DEFAULT '[]',
            exclude_node_ids  TEXT NOT NULL DEFAULT '[]',
            priority_node_ids TEXT NOT NULL DEFAULT '[]',
            test_url          TEXT NULL,
            expected_status   TEXT NULL,
            interval_secs     INTEGER NOT NULL DEFAULT 300,
            timeout_ms        INTEGER NOT NULL DEFAULT 5000,
            tolerance_ms      INTEGER NOT NULL DEFAULT 50,
            lazy              INTEGER NOT NULL DEFAULT 0,
            max_failed_times  INTEGER NOT NULL DEFAULT 3,
            lb_strategy       TEXT NULL,
            last_member_count INTEGER NOT NULL DEFAULT 0,
            created_at        TEXT NOT NULL,
            updated_at        TEXT NOT NULL,
            deleted_at        TEXT NULL
        );

        CREATE UNIQUE INDEX IF NOT EXISTS idx_proxy_groups_name_alive
            ON proxy_groups(name) WHERE deleted_at IS NULL;
        ",
    )?;
    ensure_column(conn, "port_allocations", "group_id", "TEXT NULL")?;
    conn.execute_batch(
        "
        CREATE UNIQUE INDEX IF NOT EXISTS idx_port_alloc_group
            ON port_allocations(group_id) WHERE group_id IS NOT NULL;
        ",
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (3, ?1)",
        rusqlite::params![&now],
    )?;

    // Migration v4: persist verified UDP relay support status on nodes & health checks
    ensure_column(conn, "nodes", "udp_ok", "INTEGER NULL")?;
    ensure_column(conn, "nodes", "udp_checked_at", "TEXT NULL")?;
    ensure_column(conn, "node_health_checks", "udp_ok", "INTEGER NULL")?;
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (4, ?1)",
        rusqlite::params![&now],
    )?;

    // Migration v5: static proxy list default protocol column on subscriptions
    ensure_column(
        conn,
        "subscriptions",
        "static_default_protocol",
        "TEXT NOT NULL DEFAULT 'http'",
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (5, ?1)",
        rusqlite::params![&now],
    )?;

    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    column_def: &str,
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let existing: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !existing.iter().any(|c| c == column) {
        conn.execute(
            &format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, column_def),
            [],
        )?;
    }
    Ok(())
}
