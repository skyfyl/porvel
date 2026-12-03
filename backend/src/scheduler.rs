use crate::db::connection_logs::ConnectionLogStore;
use crate::db::Database;
use crate::health_checker::HealthChecker;
use crate::sync_service::SyncService;
use chrono::{DateTime, Duration, Utc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScheduledHealthCheckSummary {
    pub checked: usize,
    pub listener_up: usize,
    pub proxy_ok: usize,
    pub proxy_failed: usize,
}

struct ResetRunningFlag(Arc<AtomicBool>);

impl Drop for ResetRunningFlag {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub fn is_health_check_due_ticks(elapsed_minutes: i64, interval_minutes: i64) -> bool {
    let effective_interval = interval_minutes.clamp(1, 1440);
    elapsed_minutes >= effective_interval
}

pub fn is_health_check_due(last_run: DateTime<Utc>, now: DateTime<Utc>, interval_minutes: i64) -> bool {
    let effective_interval = interval_minutes.clamp(1, 1440);
    now.signed_duration_since(last_run) >= Duration::minutes(effective_interval)
}

/// Runs a bounded-concurrency health & listener check across all currently runnable nodes
/// and persists the latest `node_health_checks` rows to SQLite.
pub async fn run_scheduled_health_check(
    db: &Database,
    health_checker: &Arc<HealthChecker>,
) -> ScheduledHealthCheckSummary {
    let Ok(runnable) = db.get_runnable_nodes_with_ports() else {
        tracing::warn!("Scheduled health check skipped: failed to query runnable nodes");
        return ScheduledHealthCheckSummary::default();
    };
    if runnable.is_empty() {
        return ScheduledHealthCheckSummary::default();
    }

    let sem = Arc::new(Semaphore::new(12));
    let mut handles = Vec::with_capacity(runnable.len());
    for (node, _port) in runnable {
        let hc = health_checker.clone();
        let sem_c = sem.clone();
        let node_id = node.id;
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire().await.ok()?;
            hc.check_node(&node_id, true).await.ok()
        }));
    }

    let mut summary = ScheduledHealthCheckSummary::default();
    for h in handles {
        if let Ok(Some(row)) = h.await {
            summary.checked += 1;
            if row.listener_status == "listener_up" {
                summary.listener_up += 1;
            }
            if row.proxy_status == "proxy_connectivity_ok" {
                summary.proxy_ok += 1;
            } else {
                summary.proxy_failed += 1;
            }
        }
    }
    summary
}

pub fn start_scheduler(
    db: Database,
    connection_logs: ConnectionLogStore,
    sync_service: Arc<SyncService>,
    health_checker: Arc<HealthChecker>,
) {
    drop(start_scheduler_with_tick(
        db,
        connection_logs,
        sync_service,
        health_checker,
        std::time::Duration::from_secs(60),
    ));
}

pub(crate) fn start_scheduler_with_tick(
    db: Database,
    connection_logs: ConnectionLogStore,
    sync_service: Arc<SyncService>,
    health_checker: Arc<HealthChecker>,
    tick_duration: std::time::Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tick_duration);
        // Skip immediate tick at startup so server finishes booting cleanly
        interval.tick().await;

        let mut tick_count: u64 = 0;
        let mut minutes_since_health_check: i64 = 0;
        let health_check_running = Arc::new(AtomicBool::new(false));

        loop {
            interval.tick().await;
            tick_count = tick_count.wrapping_add(1);
            minutes_since_health_check = minutes_since_health_check.saturating_add(1);

            // Auto-refresh LAN IP on network / DHCP change (skipped in fast unit-test ticks)
            if tick_duration >= std::time::Duration::from_secs(1)
                && !db.is_lan_ip_manual().unwrap_or(false)
            {
                if let Ok(Some(detected)) =
                    tokio::task::spawn_blocking(crate::config::detect_lan_ip).await
                {
                    if let Ok(Some(old_ip)) = db.sync_detected_lan_ip(&detected) {
                        tracing::info!(
                            old_lan_ip = %old_ip,
                            new_lan_ip = %detected,
                            "Auto-updated LAN IP from live network interface"
                        );
                    }
                }
            }

            let Ok(settings) = db.get_settings() else {
                continue;
            };
            // Periodically prune old health checks, audit logs & connection logs every 60 minutes
            if tick_count.is_multiple_of(60) {
                if let Ok((hc, au)) = db.prune_old_records(settings.log_retention_days) {
                    if hc > 0 || au > 0 {
                        tracing::info!(
                            health_pruned = hc,
                            audit_pruned = au,
                            "Pruned expired log records"
                        );
                    }
                }
                let conn_store = connection_logs.clone();
                let retention_days = settings.connection_log_retention_days;
                let max_rows = settings.connection_log_max_rows;
                tokio::spawn(async move {
                    match tokio::task::spawn_blocking(move || {
                        conn_store.prune(retention_days, max_rows)
                    })
                    .await
                    {
                        Ok(Ok(outcome)) => {
                            if outcome.total_deleted() > 0 {
                                tracing::info!(
                                    expired = outcome.deleted_expired,
                                    excess = outcome.deleted_excess,
                                    "Pruned expired/excess connection logs"
                                );
                            }
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(error = %err, "Failed to prune connection logs");
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "Connection log prune task failed");
                        }
                    }
                });
            }

            let now = Utc::now();

            // Periodic health & listener checks respecting `settings.health_check_interval_minutes`.
            // Uses tick counting so sub-millisecond wall-clock jitter never skips a minute.
            if is_health_check_due_ticks(
                minutes_since_health_check,
                settings.health_check_interval_minutes,
            ) && health_check_running
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                minutes_since_health_check = 0;
                let db_c = db.clone();
                let hc_c = health_checker.clone();
                let guard_flag = ResetRunningFlag(health_check_running.clone());
                let interval_mins = settings.health_check_interval_minutes.clamp(1, 1440);
                tokio::spawn(async move {
                    let _guard = guard_flag;
                    let summary = run_scheduled_health_check(&db_c, &hc_c).await;
                    tracing::info!(
                        interval_minutes = interval_mins,
                        checked = summary.checked,
                        listener_up = summary.listener_up,
                        proxy_ok = summary.proxy_ok,
                        proxy_failed = summary.proxy_failed,
                        "Scheduled periodic health check completed"
                    );
                });
            }

            if settings.system_state == "degraded" {
                tracing::warn!("Scheduler skipping auto-sync while system is degraded");
                continue;
            }
            let Ok(subs) = db.list_subscriptions(false) else {
                continue;
            };
            for sub in subs {
                if !sub.enabled || sub.source_type == "static_list" {
                    continue;
                }
                // Section 14 Exception Matrix: 401/403 auth failure -> back off retry frequency (4x, min 6h)
                let base_interval = sub.sync_interval_minutes.max(5);
                let effective_interval =
                    if sub.last_error_code.as_deref() == Some("SUBSCRIPTION_AUTH_FAILED") {
                        base_interval.saturating_mul(4).max(360)
                    } else {
                        base_interval
                    };
                let due = match sub.last_attempt_at.as_deref() {
                    None => false, // Do not auto-sync brand-new subscriptions until user triggers or schedules
                    Some(ts) => DateTime::parse_from_rfc3339(ts)
                        .map(|dt| {
                            now.signed_duration_since(dt.with_timezone(&Utc))
                                >= Duration::minutes(effective_interval)
                        })
                        .unwrap_or(false),
                };
                if due {
                    tracing::info!(sub_id = %sub.id, sub_name = %sub.name, "Triggering scheduled upstream sync");
                    let _ = sync_service.spawn_single_sync(
                        sub.id,
                        "scheduled".to_string(),
                        "apply".to_string(),
                        false,
                    );
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_health_check_due_respects_interval_and_clamps() {
        let base = Utc::now();
        assert!(!is_health_check_due(base, base + Duration::minutes(29), 30));
        assert!(is_health_check_due(base, base + Duration::minutes(30), 30));
        assert!(is_health_check_due(base, base + Duration::minutes(45), 30));

        // Lower bound clamp: <= 0 treated as 1 minute
        assert!(!is_health_check_due(base, base + Duration::seconds(30), 0));
        assert!(is_health_check_due(base, base + Duration::minutes(1), 0));

        // Upper bound clamp: > 1440 treated as 1440 minutes (24h)
        assert!(!is_health_check_due(base, base + Duration::minutes(1439), 5000));
        assert!(is_health_check_due(base, base + Duration::minutes(1440), 5000));

        // Tick-based check (immune to wall-clock sub-ms jitter)
        assert!(!is_health_check_due_ticks(0, 1));
        assert!(is_health_check_due_ticks(1, 1));
        assert!(is_health_check_due_ticks(1, 0)); // clamped to 1
        assert!(!is_health_check_due_ticks(29, 30));
        assert!(is_health_check_due_ticks(30, 30));
        assert!(!is_health_check_due_ticks(1439, 5000));
        assert!(is_health_check_due_ticks(1440, 5000));
    }

    #[tokio::test]
    async fn test_scheduler_loop_triggers_health_check_on_interval() {
        use crate::auth::AuthManager;
        use crate::config::AppConfig;
        use crate::mihomo::manager::MihomoManager;
        use crate::models::CreateSubscriptionReq;
        use tempfile::TempDir;

        let tmp = TempDir::new().unwrap();
        let cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19998);
        cfg.ensure_dirs().unwrap();
        let db = Database::open(&cfg.db_path, "127.0.0.1").unwrap();
        let connection_logs = ConnectionLogStore::open(&cfg.connection_logs_db_path()).unwrap();
        let auth = Arc::new(AuthManager::load_or_init(&cfg).unwrap());
        let mihomo = Arc::new(MihomoManager::new(cfg.clone(), auth.mihomo_secret()).unwrap());
        let sync_service = Arc::new(SyncService::new(db.clone(), auth.clone(), mihomo).unwrap());
        let hc = Arc::new(HealthChecker::new(db.clone(), auth));

        let closed_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = closed_sock.local_addr().unwrap().port();
        drop(closed_sock);

        db.set_setting("listen_ip", "127.0.0.1").unwrap();
        db.set_setting("health_check_interval_minutes", "1").unwrap();

        let sub = db
            .create_subscription(&CreateSubscriptionReq {
                name: "LoopTestSub".into(),
                sub_store_ref: "http://127.0.0.1:1/test".into(),
                source_type: Some("direct_yaml".into()),
                output_format: "mihomo".into(),
                static_default_protocol: "http".into(),
                enabled: true,
                sync_interval_minutes: 360,
            })
            .unwrap();
        let now = Utc::now().to_rfc3339();
        let node_id = "loop-hc-node-1";
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO nodes (
                    id, subscription_id, source_node_id, logical_key, config_fingerprint,
                    display_name, mihomo_name, protocol, server, server_port,
                    normalized_config, incompatible_reason, status, enabled,
                    first_seen_at, last_seen_at, missing_since, deleted_at, created_at, updated_at
                 ) VALUES (?1, ?2, NULL, 'lk-loop-1', 'fp-loop-1', 'Loop Node 1', 'L01__Loop_Node_1',
                           'ss', '127.0.0.1', 443, '{}', NULL, 'ACTIVE', 1, ?3, ?3, NULL, NULL, ?3, ?3)",
                rusqlite::params![node_id, &sub.id, &now],
            )?;
            conn.execute(
                "INSERT INTO port_allocations (port, node_id, status, allocated_at, updated_at)
                 VALUES (?1, ?2, 'allocated', ?3, ?3)",
                rusqlite::params![closed_port, node_id, &now],
            )?;
            Ok(())
        })
        .unwrap();

        let handle = start_scheduler_with_tick(
            db.clone(),
            connection_logs,
            sync_service,
            hc,
            std::time::Duration::from_millis(40),
        );

        // Wait up to 600ms for tick 1 to trigger & persist a health check row
        let mut persisted = 0usize;
        for _ in 0..30 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            persisted = db.list_recent_health_checks(Some(node_id), 10).unwrap().len();
            if persisted >= 1 {
                break;
            }
        }
        handle.abort();
        assert!(
            persisted >= 1,
            "Expected scheduler loop with interval=1 to trigger health check on tick 1"
        );
    }

    #[tokio::test]
    async fn test_run_scheduled_health_check_persists_results() {
        use crate::auth::AuthManager;
        use crate::config::AppConfig;
        use crate::models::CreateSubscriptionReq;
        use tempfile::TempDir;

        let tmp = TempDir::new().unwrap();
        let cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19999);
        cfg.ensure_dirs().unwrap();
        let db = Database::open(&cfg.db_path, "127.0.0.1").unwrap();
        let auth = Arc::new(AuthManager::load_or_init(&cfg).unwrap());
        let hc = Arc::new(HealthChecker::new(db.clone(), auth));

        // 1. Empty runnable set -> zero checks
        let empty = run_scheduled_health_check(&db, &hc).await;
        assert_eq!(empty.checked, 0);

        // 2. Add 1 active runnable node bound to an unused closed local port (fast failure, no external network)
        let closed_sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = closed_sock.local_addr().unwrap().port();
        drop(closed_sock);

        db.set_setting("listen_ip", "127.0.0.1").unwrap();
        let sub = db
            .create_subscription(&CreateSubscriptionReq {
                name: "HealthTestSub".into(),
                sub_store_ref: "http://127.0.0.1:1/test".into(),
                source_type: Some("direct_yaml".into()),
                output_format: "mihomo".into(),
                static_default_protocol: "http".into(),
                enabled: true,
                sync_interval_minutes: 360,
            })
            .unwrap();
        let now = Utc::now().to_rfc3339();
        let node_id = "hc-node-1";
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO nodes (
                    id, subscription_id, source_node_id, logical_key, config_fingerprint,
                    display_name, mihomo_name, protocol, server, server_port,
                    normalized_config, incompatible_reason, status, enabled,
                    first_seen_at, last_seen_at, missing_since, deleted_at, created_at, updated_at
                 ) VALUES (?1, ?2, NULL, 'lk-hc-1', 'fp-hc-1', 'HC Node 1', 'H01__HC_Node_1',
                           'ss', '127.0.0.1', 443, '{}', NULL, 'ACTIVE', 1, ?3, ?3, NULL, NULL, ?3, ?3)",
                rusqlite::params![node_id, &sub.id, &now],
            )?;
            conn.execute(
                "INSERT INTO port_allocations (port, node_id, status, allocated_at, updated_at)
                 VALUES (?1, ?2, 'allocated', ?3, ?3)",
                rusqlite::params![closed_port, node_id, &now],
            )?;
            Ok(())
        })
        .unwrap();

        let summary = run_scheduled_health_check(&db, &hc).await;
        assert_eq!(summary.checked, 1);
        assert_eq!(summary.listener_up, 0);
        assert_eq!(summary.proxy_failed, 1);

        let rows = db.list_recent_health_checks(Some(node_id), 5).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].listener_status, "listener_down");
    }
}
