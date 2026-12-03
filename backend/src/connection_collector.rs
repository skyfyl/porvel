use crate::db::connection_logs::{format_millis_rfc3339, ConnectionLogStore, NewConnectionLog};
use crate::db::repo::ConnectionRoutingMetadata;
use crate::db::Database;
use crate::mihomo::client::{
    MihomoConnection, MihomoConnectionMetadata, MihomoConnectionsResponse,
};
use crate::mihomo::manager::SharedMihomoManager;
use crate::models::{ActiveConnectionDto, ActiveConnectionsSnapshot};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

pub const MAX_PENDING_QUEUE: usize = 5_000;
const FLUSH_BATCH_TRIGGER: usize = 200;
const FLUSH_MAX_BATCH: usize = 500;
const FLUSH_INTERVAL: Duration = Duration::from_secs(5);
pub const FAILURE_CLOSE_THRESHOLD: u32 = 10;
const NAME_CACHE_TTL: Duration = Duration::from_secs(30);
const ONDEMAND_CACHE_TTL: Duration = Duration::from_millis(500);
const DB_WRITE_BACKOFF: Duration = Duration::from_secs(60);
const HIGH_ACTIVE_THRESHOLD: usize = 2_000;

/// Built-in egress IP check hosts used by `health_checker.rs`.
const INTERNAL_EGRESS_PROBE_HOSTS: &[&str] = &["ip-api.com", "ipwho.is", "api.ipify.org"];

#[derive(Debug, Clone)]
struct TrackedConnection {
    conn_id: String,
    started_at_ms: i64,
    source_ip: String,
    source_port: u16,
    inbound_port: u16,
    inbound_kind: String,
    inbound_type: String,
    network: String,
    target_host: String,
    target_ip: String,
    target_port: u16,
    group_name: Option<String>,
    node_mihomo_name: String,
    node_display_name: String,
    subscription_name: Option<String>,
    chains: Vec<String>,
    upload_bytes: u64,
    download_bytes: u64,
}

impl TrackedConnection {
    fn into_closed_record(self, closed_at_ms: i64) -> NewConnectionLog {
        let duration_ms = closed_at_ms.saturating_sub(self.started_at_ms).max(0);
        NewConnectionLog {
            conn_id: self.conn_id,
            started_at_ms: self.started_at_ms,
            closed_at_ms,
            duration_ms,
            source_ip: self.source_ip,
            source_port: self.source_port,
            inbound_port: self.inbound_port,
            inbound_kind: self.inbound_kind,
            inbound_type: self.inbound_type,
            network: self.network,
            target_host: self.target_host,
            target_ip: self.target_ip,
            target_port: self.target_port,
            group_name: self.group_name,
            node_mihomo_name: self.node_mihomo_name,
            node_display_name: self.node_display_name,
            subscription_name: self.subscription_name,
            chains: self.chains,
            upload_bytes: self.upload_bytes,
            download_bytes: self.download_bytes,
        }
    }
}

#[derive(Default)]
struct RoutingNameCache {
    meta: ConnectionRoutingMetadata,
    refreshed_at: Option<Instant>,
}

struct CollectorRuntime {
    tracked: HashMap<String, TrackedConnection>,
    pending_flush: VecDeque<NewConnectionLog>,
    prev_sample_at: Option<Instant>,
    last_flush_at: Instant,
    consecutive_failures: u32,
    write_paused_until: Option<Instant>,
}

impl Default for CollectorRuntime {
    fn default() -> Self {
        Self {
            tracked: HashMap::new(),
            pending_flush: VecDeque::new(),
            prev_sample_at: None,
            last_flush_at: Instant::now(),
            consecutive_failures: 0,
            write_paused_until: None,
        }
    }
}

#[derive(Default)]
struct OnDemandCache {
    cached_at: Option<Instant>,
    snapshot: Option<ActiveConnectionsSnapshot>,
    prev_bytes: HashMap<String, (u64, u64)>,
    prev_at: Option<Instant>,
}

pub struct ConnectionCollector {
    db: Database,
    mihomo: SharedMihomoManager,
    store: ConnectionLogStore,
    snapshot: RwLock<ActiveConnectionsSnapshot>,
    ondemand: tokio::sync::Mutex<OnDemandCache>,
    name_cache: RwLock<RoutingNameCache>,
    runtime: Mutex<CollectorRuntime>,
    dropped_log_count: AtomicU64,
    started: AtomicBool,
    shutdown: AtomicBool,
    wakeup: Notify,
}

impl ConnectionCollector {
    pub fn new(db: Database, mihomo: SharedMihomoManager, store: ConnectionLogStore) -> Arc<Self> {
        let now_str = format_millis_rfc3339(Utc::now().timestamp_millis());
        let initial_enabled = db
            .get_settings()
            .map(|s| s.connection_log_enabled)
            .unwrap_or(true);
        let initial_snapshot = ActiveConnectionsSnapshot {
            collected_at: now_str,
            collector_enabled: initial_enabled,
            mihomo_available: false,
            active_count: 0,
            upload_speed_bps: 0,
            download_speed_bps: 0,
            upload_total_bytes: 0,
            download_total_bytes: 0,
            mihomo_memory_bytes: 0,
            dropped_log_count: 0,
            items: Vec::new(),
        };

        Arc::new(Self {
            db,
            mihomo,
            store,
            snapshot: RwLock::new(initial_snapshot),
            ondemand: tokio::sync::Mutex::new(OnDemandCache::default()),
            name_cache: RwLock::new(RoutingNameCache::default()),
            runtime: Mutex::new(CollectorRuntime::default()),
            dropped_log_count: AtomicU64::new(0),
            started: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            wakeup: Notify::new(),
        })
    }

    /// Starts the background polling & batch-flushing task (idempotent).
    pub fn start(self: &Arc<Self>) {
        if self
            .started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let collector = Arc::clone(self);
        tokio::spawn(async move {
            collector.run_loop().await;
        });
    }

    pub fn notify_settings_changed(&self) {
        self.wakeup.notify_one();
    }

    pub fn dropped_log_count(&self) -> u64 {
        self.dropped_log_count.load(Ordering::Relaxed)
    }

    pub fn clear_pending_queue(&self) {
        let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
        rt.pending_flush.clear();
    }

    /// Returns a fresh `port -> label` map from the routing metadata cache.
    pub fn port_labels_snapshot(&self) -> HashMap<u16, String> {
        let meta = self.get_routing_metadata();
        meta.ports
            .iter()
            .map(|(port, info)| (*port, info.label.clone()))
            .collect()
    }

    /// Stops background polling and flushes all pending (and currently tracked) connection records.
    pub async fn flush_on_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.wakeup.notify_waiters();

        let settings = self.db.get_settings().ok();
        let ignore_internal = settings
            .as_ref()
            .map(|s| s.connection_log_ignore_internal)
            .unwrap_or(true);
        let health_target = settings
            .as_ref()
            .map(|s| s.health_check_target.clone())
            .unwrap_or_else(|| "http://cp.cloudflare.com/generate_204".to_string());
        let enabled = settings
            .as_ref()
            .map(|s| s.connection_log_enabled)
            .unwrap_or(true);

        let now_ms = Utc::now().timestamp_millis();
        let batch: Vec<NewConnectionLog> = {
            let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
            if enabled {
                let remaining: Vec<TrackedConnection> =
                    rt.tracked.drain().map(|(_, v)| v).collect();
                for entry in remaining {
                    if ignore_internal
                        && is_internal_probe(&entry.source_ip, &entry.target_host, &health_target)
                    {
                        continue;
                    }
                    if rt.pending_flush.len() < MAX_PENDING_QUEUE {
                        rt.pending_flush.push_back(entry.into_closed_record(now_ms));
                    } else {
                        self.dropped_log_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
            } else {
                rt.tracked.clear();
            }
            rt.pending_flush.drain(..).collect()
        };

        if batch.is_empty() {
            return;
        }
        let store = self.store.clone();
        let count = batch.len();
        match tokio::task::spawn_blocking(move || store.insert_batch(&batch)).await {
            Ok(Ok(inserted)) => {
                tracing::info!(inserted, "Flushed connection logs on shutdown");
            }
            Ok(Err(err)) => {
                tracing::error!(error = %err, count, "Failed to flush connection logs on shutdown");
            }
            Err(err) => {
                tracing::error!(error = %err, count, "Shutdown connection log flush task failed");
            }
        }
    }

    /// Returns the active connections snapshot.
    /// - When `connection_log_enabled == true` and collector is running: serves the in-memory `RwLock` snapshot with zero Mihomo amplification.
    /// - When `connection_log_enabled == false` (dormant mode) or collector not started: performs an on-demand Mihomo `/connections` passthrough with a 500ms cache.
    pub async fn get_active_snapshot(
        &self,
        port: Option<u16>,
        source_ip: Option<&str>,
        search: Option<&str>,
    ) -> ActiveConnectionsSnapshot {
        let enabled = self
            .db
            .get_settings()
            .map(|s| s.connection_log_enabled)
            .unwrap_or(true);

        let mut snap = if enabled && self.started.load(Ordering::Relaxed) {
            let mut s = self
                .snapshot
                .read()
                .expect("snapshot rwlock poisoned")
                .clone();
            s.collector_enabled = true;
            s.dropped_log_count = self.dropped_log_count();
            s
        } else {
            self.fetch_ondemand_snapshot(enabled).await
        };

        apply_active_filters(&mut snap, port, source_ip, search);
        snap
    }

    async fn fetch_ondemand_snapshot(&self, collector_enabled: bool) -> ActiveConnectionsSnapshot {
        let mut cache = self.ondemand.lock().await;
        let now_mono = Instant::now();
        if let (Some(cached_at), Some(ref snap)) = (cache.cached_at, &cache.snapshot) {
            if now_mono.duration_since(cached_at) < ONDEMAND_CACHE_TTL {
                let mut cloned = snap.clone();
                cloned.collector_enabled = collector_enabled;
                cloned.dropped_log_count = self.dropped_log_count();
                return cloned;
            }
        }

        let now_wall_ms = Utc::now().timestamp_millis();
        let meta = self.get_routing_metadata();
        let snap = match self.mihomo.client().get_connections().await {
            Ok(resp) => {
                let dt_secs = cache
                    .prev_at
                    .map(|t| now_mono.duration_since(t).as_secs_f64())
                    .filter(|&d| d > 0.0 && d < 30.0);
                let mut next_bytes = HashMap::with_capacity(resp.connections.len());
                let mut items = Vec::with_capacity(resp.connections.len());
                let mut total_up_speed: u64 = 0;
                let mut total_down_speed: u64 = 0;

                for conn in resp.connections {
                    let resolved = resolve_connection_meta(&conn, &meta);
                    let started_at_ms = parse_started_at_ms(&conn.start, now_wall_ms);
                    let duration_ms = now_wall_ms.saturating_sub(started_at_ms).max(0);
                    let (up_speed, down_speed) = match (dt_secs, cache.prev_bytes.get(&conn.id)) {
                        (Some(dt), Some(&(prev_up, prev_down))) => {
                            let d = dt.max(0.1);
                            (
                                ((conn.upload.saturating_sub(prev_up)) as f64 / d).round() as u64,
                                ((conn.download.saturating_sub(prev_down)) as f64 / d).round()
                                    as u64,
                            )
                        }
                        _ => (0, 0),
                    };
                    total_up_speed = total_up_speed.saturating_add(up_speed);
                    total_down_speed = total_down_speed.saturating_add(down_speed);
                    next_bytes.insert(conn.id.clone(), (conn.upload, conn.download));

                    items.push(ActiveConnectionDto {
                        id: conn.id,
                        started_at: format_millis_rfc3339(started_at_ms),
                        duration_ms,
                        source_ip: conn.metadata.source_ip,
                        source_port: conn.metadata.source_port,
                        inbound_port: resolved.inbound_port,
                        inbound_kind: resolved.inbound_kind,
                        inbound_type: resolved.inbound_type,
                        network: resolved.network,
                        target_host: resolved.target_host,
                        target_ip: conn.metadata.destination_ip,
                        target_port: conn.metadata.destination_port,
                        group_name: resolved.group_name,
                        node_mihomo_name: resolved.node_mihomo_name,
                        node_display_name: resolved.node_display_name,
                        subscription_name: resolved.subscription_name,
                        chains: conn.chains,
                        upload_bytes: conn.upload,
                        download_bytes: conn.download,
                        upload_speed_bps: up_speed,
                        download_speed_bps: down_speed,
                    });
                }

                cache.prev_bytes = next_bytes;
                cache.prev_at = Some(now_mono);

                ActiveConnectionsSnapshot {
                    collected_at: format_millis_rfc3339(now_wall_ms),
                    collector_enabled,
                    mihomo_available: true,
                    active_count: items.len(),
                    upload_speed_bps: total_up_speed,
                    download_speed_bps: total_down_speed,
                    upload_total_bytes: resp.upload_total,
                    download_total_bytes: resp.download_total,
                    mihomo_memory_bytes: resp.memory,
                    dropped_log_count: self.dropped_log_count(),
                    items,
                }
            }
            Err(_) => ActiveConnectionsSnapshot {
                collected_at: format_millis_rfc3339(now_wall_ms),
                collector_enabled,
                mihomo_available: false,
                active_count: 0,
                upload_speed_bps: 0,
                download_speed_bps: 0,
                upload_total_bytes: 0,
                download_total_bytes: 0,
                mihomo_memory_bytes: 0,
                dropped_log_count: self.dropped_log_count(),
                items: Vec::new(),
            },
        };

        cache.cached_at = Some(now_mono);
        cache.snapshot = Some(snap.clone());
        snap
    }

    async fn run_loop(self: Arc<Self>) {
        loop {
            if self.shutdown.load(Ordering::SeqCst) {
                break;
            }

            let settings = match self.db.get_settings() {
                Ok(s) => s,
                Err(err) => {
                    tracing::warn!(error = %err, "ConnectionCollector failed to load settings");
                    self.sleep_or_wake(Duration::from_secs(2)).await;
                    continue;
                }
            };

            // Dormant mode when disabled: clear tracked without writing, zero Mihomo polling
            if !settings.connection_log_enabled {
                {
                    let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
                    rt.tracked.clear();
                    rt.prev_sample_at = None;
                    rt.consecutive_failures = 0;
                }
                {
                    let mut snap = self.snapshot.write().expect("snapshot rwlock poisoned");
                    snap.collector_enabled = false;
                    snap.active_count = 0;
                    snap.upload_speed_bps = 0;
                    snap.download_speed_bps = 0;
                    snap.items.clear();
                    snap.collected_at = format_millis_rfc3339(Utc::now().timestamp_millis());
                }
                // Flush any remaining pre-disable pending records if present
                self.maybe_flush_pending(false).await;
                self.sleep_or_wake(Duration::from_secs(2)).await;
                continue;
            }

            let sample_interval_ms = settings.connection_log_sample_interval_ms.clamp(500, 5000) as u64;
            let now_wall_ms = Utc::now().timestamp_millis();
            let now_mono = Instant::now();

            let active_count = match self.mihomo.client().get_connections().await {
                Ok(resp) => self.process_sample(
                    resp,
                    now_wall_ms,
                    now_mono,
                    settings.connection_log_ignore_internal,
                    &settings.health_check_target,
                    sample_interval_ms,
                ),
                Err(err) => {
                    tracing::debug!(error = %err, "ConnectionCollector failed to poll Mihomo /connections");
                    self.handle_poll_failure(
                        now_wall_ms,
                        settings.connection_log_ignore_internal,
                        &settings.health_check_target,
                    );
                    0
                }
            };

            self.maybe_flush_pending(false).await;

            // Adaptive backoff under very high concurrency (> 2000 active connections)
            let next_sleep_ms = if active_count > HIGH_ACTIVE_THRESHOLD {
                sample_interval_ms.max(2500)
            } else {
                sample_interval_ms
            };
            self.sleep_or_wake(Duration::from_millis(next_sleep_ms)).await;
        }
    }

    async fn sleep_or_wake(&self, dur: Duration) {
        tokio::select! {
            _ = tokio::time::sleep(dur) => {}
            _ = self.wakeup.notified() => {}
        }
    }

    fn get_routing_metadata(&self) -> ConnectionRoutingMetadata {
        let needs_refresh = {
            let guard = self.name_cache.read().expect("name_cache rwlock poisoned");
            guard
                .refreshed_at
                .map(|t| t.elapsed() >= NAME_CACHE_TTL)
                .unwrap_or(true)
        };
        if needs_refresh {
            if let Ok(fresh) = self.db.load_connection_routing_metadata() {
                let mut guard = self.name_cache.write().expect("name_cache rwlock poisoned");
                guard.meta = fresh.clone();
                guard.refreshed_at = Some(Instant::now());
                return fresh;
            }
        }
        self.name_cache
            .read()
            .expect("name_cache rwlock poisoned")
            .meta
            .clone()
    }

    /// Processes a successful Mihomo `/connections` snapshot: computes speeds, detects closed connections,
    /// filters internal probes, enqueues closed records, and updates the in-memory `ActiveConnectionsSnapshot`.
    pub(crate) fn process_sample(
        &self,
        resp: MihomoConnectionsResponse,
        now_wall_ms: i64,
        now_mono: Instant,
        ignore_internal: bool,
        health_check_target: &str,
        sample_interval_ms: u64,
    ) -> usize {
        let meta = self.get_routing_metadata();
        let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
        rt.consecutive_failures = 0;

        let had_prev_sample = rt.prev_sample_at.is_some();
        let dt_secs = rt
            .prev_sample_at
            .map(|t| now_mono.duration_since(t).as_secs_f64())
            .unwrap_or(sample_interval_ms as f64 / 1000.0)
            .max(0.1);
        let prev_wall_approx_ms = now_wall_ms.saturating_sub((dt_secs * 1000.0) as i64);

        let mut current_ids = HashSet::with_capacity(resp.connections.len());
        let mut items = Vec::with_capacity(resp.connections.len());
        let mut total_up_speed: u64 = 0;
        let mut total_down_speed: u64 = 0;

        for conn in resp.connections {
            if conn.id.is_empty() {
                continue;
            }
            current_ids.insert(conn.id.clone());

            let resolved = resolve_connection_meta(&conn, &meta);
            let started_at_ms = parse_started_at_ms(&conn.start, now_wall_ms);
            let duration_ms = now_wall_ms.saturating_sub(started_at_ms).max(0);

            let (up_speed, down_speed) = if let Some(prev) = rt.tracked.get(&conn.id) {
                (
                    ((conn.upload.saturating_sub(prev.upload_bytes)) as f64 / dt_secs).round()
                        as u64,
                    ((conn.download.saturating_sub(prev.download_bytes)) as f64 / dt_secs).round()
                        as u64,
                )
            } else if had_prev_sample && started_at_ms >= prev_wall_approx_ms.saturating_sub(2000) {
                (
                    (conn.upload as f64 / dt_secs).round() as u64,
                    (conn.download as f64 / dt_secs).round() as u64,
                )
            } else {
                // First sample after startup (or pre-existing long connection): avoid fake speed spike
                (0, 0)
            };

            total_up_speed = total_up_speed.saturating_add(up_speed);
            total_down_speed = total_down_speed.saturating_add(down_speed);

            let tracked_entry = TrackedConnection {
                conn_id: conn.id.clone(),
                started_at_ms,
                source_ip: conn.metadata.source_ip.clone(),
                source_port: conn.metadata.source_port,
                inbound_port: resolved.inbound_port,
                inbound_kind: resolved.inbound_kind.clone(),
                inbound_type: resolved.inbound_type.clone(),
                network: resolved.network.clone(),
                target_host: resolved.target_host.clone(),
                target_ip: conn.metadata.destination_ip.clone(),
                target_port: conn.metadata.destination_port,
                group_name: resolved.group_name.clone(),
                node_mihomo_name: resolved.node_mihomo_name.clone(),
                node_display_name: resolved.node_display_name.clone(),
                subscription_name: resolved.subscription_name.clone(),
                chains: conn.chains.clone(),
                upload_bytes: conn.upload,
                download_bytes: conn.download,
            };
            rt.tracked.insert(conn.id.clone(), tracked_entry);

            items.push(ActiveConnectionDto {
                id: conn.id,
                started_at: format_millis_rfc3339(started_at_ms),
                duration_ms,
                source_ip: conn.metadata.source_ip,
                source_port: conn.metadata.source_port,
                inbound_port: resolved.inbound_port,
                inbound_kind: resolved.inbound_kind,
                inbound_type: resolved.inbound_type,
                network: resolved.network,
                target_host: resolved.target_host,
                target_ip: conn.metadata.destination_ip,
                target_port: conn.metadata.destination_port,
                group_name: resolved.group_name,
                node_mihomo_name: resolved.node_mihomo_name,
                node_display_name: resolved.node_display_name,
                subscription_name: resolved.subscription_name,
                chains: conn.chains,
                upload_bytes: conn.upload,
                download_bytes: conn.download,
                upload_speed_bps: up_speed,
                download_speed_bps: down_speed,
            });
        }

        // Detect closed connections (tracked entries absent from current_ids)
        let closed_ids: Vec<String> = rt
            .tracked
            .keys()
            .filter(|id| !current_ids.contains(*id))
            .cloned()
            .collect();
        for id in closed_ids {
            if let Some(entry) = rt.tracked.remove(&id) {
                if ignore_internal
                    && is_internal_probe(&entry.source_ip, &entry.target_host, health_check_target)
                {
                    continue;
                }
                if rt.pending_flush.len() < MAX_PENDING_QUEUE {
                    rt.pending_flush
                        .push_back(entry.into_closed_record(now_wall_ms));
                } else {
                    self.dropped_log_count.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        rt.prev_sample_at = Some(now_mono);
        drop(rt);

        let active_count = items.len();
        let new_snapshot = ActiveConnectionsSnapshot {
            collected_at: format_millis_rfc3339(now_wall_ms),
            collector_enabled: true,
            mihomo_available: true,
            active_count,
            upload_speed_bps: total_up_speed,
            download_speed_bps: total_down_speed,
            upload_total_bytes: resp.upload_total,
            download_total_bytes: resp.download_total,
            mihomo_memory_bytes: resp.memory,
            dropped_log_count: self.dropped_log_count(),
            items,
        };
        *self.snapshot.write().expect("snapshot rwlock poisoned") = new_snapshot;

        active_count
    }

    /// Handles a transient or persistent Mihomo `/connections` poll error.
    /// Preserves `tracked` until `consecutive_failures >= FAILURE_CLOSE_THRESHOLD` (10)
    /// so brief Mihomo reloads don't cause false mass-close storms.
    pub(crate) fn handle_poll_failure(
        &self,
        now_wall_ms: i64,
        ignore_internal: bool,
        health_check_target: &str,
    ) {
        let archived = {
            let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
            rt.consecutive_failures = rt.consecutive_failures.saturating_add(1);
            if rt.consecutive_failures == FAILURE_CLOSE_THRESHOLD {
                let remaining: Vec<TrackedConnection> =
                    rt.tracked.drain().map(|(_, v)| v).collect();
                for entry in remaining {
                    if ignore_internal
                        && is_internal_probe(
                            &entry.source_ip,
                            &entry.target_host,
                            health_check_target,
                        )
                    {
                        continue;
                    }
                    if rt.pending_flush.len() < MAX_PENDING_QUEUE {
                        rt.pending_flush
                            .push_back(entry.into_closed_record(now_wall_ms));
                    } else {
                        self.dropped_log_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
                rt.prev_sample_at = None;
                true
            } else {
                false
            }
        };

        let mut snap = self.snapshot.write().expect("snapshot rwlock poisoned");
        snap.mihomo_available = false;
        snap.collected_at = format_millis_rfc3339(now_wall_ms);
        snap.dropped_log_count = self.dropped_log_count();
        if archived {
            snap.active_count = 0;
            snap.upload_speed_bps = 0;
            snap.download_speed_bps = 0;
            snap.items.clear();
        }
    }

    pub(crate) async fn maybe_flush_pending(&self, force: bool) -> usize {
        let batch: Vec<NewConnectionLog> = {
            let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
            if rt.pending_flush.is_empty() {
                return 0;
            }
            if !force {
                if let Some(until) = rt.write_paused_until {
                    if Instant::now() < until {
                        return 0;
                    }
                    rt.write_paused_until = None;
                }
                let time_due = rt.last_flush_at.elapsed() >= FLUSH_INTERVAL;
                let count_due = rt.pending_flush.len() >= FLUSH_BATCH_TRIGGER;
                if !time_due && !count_due {
                    return 0;
                }
            }
            let take_n = rt.pending_flush.len().min(FLUSH_MAX_BATCH);
            rt.last_flush_at = Instant::now();
            rt.pending_flush.drain(..take_n).collect()
        };

        if batch.is_empty() {
            return 0;
        }

        let batch_for_write = batch.clone();
        let store = self.store.clone();
        match tokio::task::spawn_blocking(move || store.insert_batch(&batch_for_write)).await {
            Ok(Ok(inserted)) => inserted,
            Ok(Err(err)) => {
                tracing::error!(
                    error = %err,
                    batch_len = batch.len(),
                    "Failed to write connection logs batch; pausing disk writes for 60s"
                );
                let mut rt = self.runtime.lock().expect("collector runtime lock poisoned");
                rt.write_paused_until = Some(Instant::now() + DB_WRITE_BACKOFF);
                // Re-queue failed records up to MAX_PENDING_QUEUE
                for rec in batch.into_iter().rev() {
                    if rt.pending_flush.len() < MAX_PENDING_QUEUE {
                        rt.pending_flush.push_front(rec);
                    } else {
                        self.dropped_log_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
                0
            }
            Err(err) => {
                tracing::error!(error = %err, "Connection log flush blocking task panicked");
                0
            }
        }
    }
}

struct ResolvedConnectionMeta {
    inbound_port: u16,
    inbound_kind: String,
    inbound_type: String,
    network: String,
    target_host: String,
    group_name: Option<String>,
    node_mihomo_name: String,
    node_display_name: String,
    subscription_name: Option<String>,
}

pub fn extract_inbound_port(meta: &MihomoConnectionMetadata) -> u16 {
    if meta.inbound_port > 0 {
        return meta.inbound_port;
    }
    if let Some(rest) = meta.inbound_name.trim().strip_prefix("listener_") {
        if let Ok(port) = rest.parse::<u16>() {
            return port;
        }
    }
    0
}

fn resolve_connection_meta(
    conn: &MihomoConnection,
    routing: &ConnectionRoutingMetadata,
) -> ResolvedConnectionMeta {
    let inbound_port = extract_inbound_port(&conn.metadata);
    let port_meta = if inbound_port > 0 {
        routing.ports.get(&inbound_port)
    } else {
        None
    };

    // Match group from chains first, then port allocation
    let group_from_chains = conn
        .chains
        .iter()
        .find_map(|c| routing.groups_by_mihomo.get(c).cloned());

    let (inbound_kind, group_name) = if let Some(g_name) = group_from_chains {
        ("group".to_string(), Some(g_name))
    } else if let Some(pm) = port_meta {
        (pm.kind.clone(), pm.group_name.clone())
    } else {
        ("unknown".to_string(), None)
    };

    // Final exit proxy is chains.first(); fallback to port's bound node if chains is empty
    let node_mihomo_name = conn
        .chains
        .first()
        .cloned()
        .or_else(|| port_meta.and_then(|pm| pm.node_mihomo_name.clone()))
        .unwrap_or_default();

    let (node_display_name, subscription_name) =
        if let Some(node_meta) = routing.nodes_by_mihomo.get(&node_mihomo_name) {
            (
                node_meta.display_name.clone(),
                Some(node_meta.subscription_name.clone()),
            )
        } else if let Some(pm) = port_meta {
            if pm.node_mihomo_name.as_deref() == Some(node_mihomo_name.as_str()) {
                (
                    pm.node_display_name
                        .clone()
                        .unwrap_or_else(|| node_mihomo_name.clone()),
                    pm.subscription_name.clone(),
                )
            } else {
                (node_mihomo_name.clone(), None)
            }
        } else {
            (node_mihomo_name.clone(), None)
        };

    let target_host = if !conn.metadata.host.trim().is_empty() {
        conn.metadata.host.trim().to_string()
    } else if !conn.metadata.sniff_host.trim().is_empty() {
        conn.metadata.sniff_host.trim().to_string()
    } else {
        conn.metadata.destination_ip.trim().to_string()
    };

    let network = if conn.metadata.network.trim().is_empty() {
        "tcp".to_string()
    } else {
        conn.metadata.network.trim().to_ascii_lowercase()
    };

    let inbound_type = conn.metadata.conn_type.trim().to_string();

    ResolvedConnectionMeta {
        inbound_port,
        inbound_kind,
        inbound_type,
        network,
        target_host,
        group_name,
        node_mihomo_name,
        node_display_name,
        subscription_name,
    }
}

fn parse_started_at_ms(raw: &str, fallback_ms: i64) -> i64 {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(fallback_ms)
}

pub fn extract_host_from_url(raw_url: &str) -> Option<String> {
    url::Url::parse(raw_url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

pub fn is_loopback_ip(ip_str: &str) -> bool {
    let trimmed = ip_str.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if ip.is_loopback() {
            return true;
        }
        // Handle IPv4-mapped IPv6 ::ffff:127.0.0.1
        if let IpAddr::V6(v6) = ip {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_loopback();
            }
        }
    }
    false
}

/// Returns true ONLY when the connection originates from loopback AND targets either the
/// configured `health_check_target` host or one of the platform's built-in egress probe hosts.
/// Normal localhost user traffic to any other destination is always preserved.
pub fn is_internal_probe(source_ip: &str, target_host: &str, health_check_target: &str) -> bool {
    if !is_loopback_ip(source_ip) {
        return false;
    }
    let host_lower = target_host.trim().to_ascii_lowercase();
    if host_lower.is_empty() {
        return false;
    }
    if let Some(hc_host) = extract_host_from_url(health_check_target) {
        if host_lower == hc_host {
            return true;
        }
    }
    INTERNAL_EGRESS_PROBE_HOSTS
        .iter()
        .any(|probe| host_lower == *probe)
}

fn apply_active_filters(
    snap: &mut ActiveConnectionsSnapshot,
    port: Option<u16>,
    source_ip: Option<&str>,
    search: Option<&str>,
) {
    let src_filter = source_ip.map(str::trim).filter(|s| !s.is_empty());
    let search_filter = search
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    if port.is_none() && src_filter.is_none() && search_filter.is_none() {
        return;
    }

    snap.items.retain(|item| {
        if let Some(p) = port {
            if item.inbound_port != p {
                return false;
            }
        }
        if let Some(src) = src_filter {
            if item.source_ip != src && !item.source_ip.starts_with(src) {
                return false;
            }
        }
        if let Some(ref q) = search_filter {
            let matched = item.target_host.to_ascii_lowercase().contains(q)
                || item.target_ip.to_ascii_lowercase().contains(q)
                || item.node_display_name.to_ascii_lowercase().contains(q)
                || item.node_mihomo_name.to_ascii_lowercase().contains(q)
                || item
                    .group_name
                    .as_deref()
                    .map(|g| g.to_ascii_lowercase().contains(q))
                    .unwrap_or(false)
                || item
                    .subscription_name
                    .as_deref()
                    .map(|s| s.to_ascii_lowercase().contains(q))
                    .unwrap_or(false)
                || item.source_ip.to_ascii_lowercase().contains(q);
            if !matched {
                return false;
            }
        }
        true
    });

    snap.active_count = snap.items.len();
    snap.upload_speed_bps = snap
        .items
        .iter()
        .fold(0u64, |acc, i| acc.saturating_add(i.upload_speed_bps));
    snap.download_speed_bps = snap
        .items
        .iter()
        .fold(0u64, |acc, i| acc.saturating_add(i.download_speed_bps));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::db::connection_logs::{ConnectionHistoryQuery, ConnectionHistorySort, ConnectionLogFilter};
    use crate::mihomo::manager::MihomoManager;
    use crate::models::CreateSubscriptionReq;
    use tempfile::TempDir;

    fn make_conn(
        id: &str,
        source_ip: &str,
        inbound_port: u16,
        inbound_name: &str,
        host: &str,
        chains: Vec<&str>,
        upload: u64,
        download: u64,
        start: &str,
    ) -> MihomoConnection {
        MihomoConnection {
            id: id.to_string(),
            metadata: MihomoConnectionMetadata {
                network: "tcp".to_string(),
                conn_type: "HTTP Connect".to_string(),
                source_ip: source_ip.to_string(),
                destination_ip: "104.18.7.192".to_string(),
                source_port: 54321,
                destination_port: 443,
                inbound_ip: "127.0.0.1".to_string(),
                inbound_port,
                inbound_name: inbound_name.to_string(),
                host: host.to_string(),
                sniff_host: String::new(),
            },
            upload,
            download,
            start: start.to_string(),
            chains: chains.into_iter().map(String::from).collect(),
            rule: String::new(),
            rule_payload: String::new(),
        }
    }

    #[test]
    fn test_extract_inbound_port_and_internal_probe_filter() {
        let mut meta = MihomoConnectionMetadata::default();
        meta.inbound_port = 30000;
        meta.inbound_name = "listener_20001".to_string();
        assert_eq!(extract_inbound_port(&meta), 30000);

        meta.inbound_port = 0;
        assert_eq!(extract_inbound_port(&meta), 20001);

        meta.inbound_name = "mixed".to_string();
        assert_eq!(extract_inbound_port(&meta), 0);

        // Internal probe filter: filters loopback -> health_check_target & egress probes
        let hc = "http://cp.cloudflare.com/generate_204";
        assert!(is_internal_probe("127.0.0.1", "cp.cloudflare.com", hc));
        assert!(is_internal_probe("::1", "CP.CLOUDFLARE.COM", hc));
        assert!(is_internal_probe("::ffff:127.0.0.1", "ip-api.com", hc));
        assert!(is_internal_probe("127.0.0.1", "ipwho.is", hc));
        assert!(is_internal_probe("127.0.0.1", "api.ipify.org", hc));

        // Preserves normal localhost user traffic!
        assert!(!is_internal_probe("127.0.0.1", "api.openai.com", hc));
        assert!(!is_internal_probe("::1", "github.com", hc));

        // Preserves LAN traffic even if visiting cp.cloudflare.com
        assert!(!is_internal_probe("192.168.1.25", "cp.cloudflare.com", hc));
        assert!(!is_internal_probe("192.168.1.25", "ip-api.com", hc));
    }

    #[tokio::test]
    async fn test_collector_lifecycle_speeds_routing_filter_and_shutdown_flush() {
        let tmp = TempDir::new().unwrap();
        let cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19991);
        cfg.ensure_dirs().unwrap();
        let db = Database::open(&cfg.db_path, "127.0.0.1").unwrap();
        let store = ConnectionLogStore::open(&cfg.connection_logs_db_path()).unwrap();
        let mihomo = Arc::new(MihomoManager::new(cfg.clone(), "secret".to_string()).unwrap());

        // Seed subscription, node, group, and port allocations
        let sub = db
            .create_subscription(&CreateSubscriptionReq {
                name: "上游源A".into(),
                sub_store_ref: "https://example.com/sub.yaml".into(),
                source_type: Some("direct_yaml".into()),
                output_format: "mihomo".into(),
                static_default_protocol: "http".into(),
                enabled: true,
                sync_interval_minutes: 360,
            })
            .unwrap();
        let now_str = Utc::now().to_rfc3339();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO nodes (
                    id, subscription_id, source_node_id, logical_key, config_fingerprint,
                    display_name, mihomo_name, protocol, server, server_port,
                    normalized_config, incompatible_reason, status, enabled,
                    first_seen_at, last_seen_at, missing_since, deleted_at, created_at, updated_at
                 ) VALUES ('n1', ?1, NULL, 'lk1', 'fp1', '香港 BGP-02', 'A01__HK02__9ab12c34',
                           'ss', '1.2.3.4', 443, '{}', NULL, 'ACTIVE', 1, ?2, ?2, NULL, NULL, ?2, ?2)",
                rusqlite::params![&sub.id, &now_str],
            )?;
            conn.execute(
                "INSERT INTO proxy_groups (
                    id, name, mihomo_name, group_type, enabled, filter_json,
                    created_at, updated_at
                 ) VALUES ('g1', '香港优选', 'GRP__11111111', 'url-test', 1, '{}', ?1, ?1)",
                rusqlite::params![&now_str],
            )?;
            conn.execute(
                "INSERT INTO port_allocations (port, group_id, status, allocated_at, updated_at)
                 VALUES (30000, 'g1', 'allocated', ?1, ?1)",
                rusqlite::params![&now_str],
            )?;
            Ok(())
        })
        .unwrap();

        let collector = ConnectionCollector::new(db.clone(), mihomo, store.clone());
        let t0 = Instant::now();
        let base_ms = Utc::now().timestamp_millis();
        let start_str = format_millis_rfc3339(base_ms - 5_000);

        // Tick 1: 1 real LAN connection + 1 internal health probe + 1 normal localhost user connection
        let resp1 = MihomoConnectionsResponse {
            download_total: 1000,
            upload_total: 200,
            memory: 10_000,
            connections: vec![
                make_conn(
                    "lan-1",
                    "192.168.1.25",
                    0,
                    "listener_30000",
                    "api.openai.com",
                    vec!["A01__HK02__9ab12c34", "GRP__11111111"],
                    100,
                    500,
                    &start_str,
                ),
                make_conn(
                    "probe-1",
                    "127.0.0.1",
                    30000,
                    "listener_30000",
                    "cp.cloudflare.com",
                    vec!["A01__HK02__9ab12c34"],
                    50,
                    50,
                    &start_str,
                ),
                make_conn(
                    "local-user-1",
                    "127.0.0.1",
                    30000,
                    "listener_30000",
                    "github.com",
                    vec!["A01__HK02__9ab12c34", "GRP__11111111"],
                    50,
                    450,
                    &start_str,
                ),
            ],
        };
        let hc = "http://cp.cloudflare.com/generate_204";
        let active1 = collector.process_sample(resp1, base_ms, t0, true, hc, 1000);
        assert_eq!(active1, 3);

        // Verify metadata resolution on active snapshot
        let snap1 = collector.snapshot.read().unwrap().clone();
        let lan_item = snap1.items.iter().find(|i| i.id == "lan-1").unwrap();
        assert_eq!(lan_item.inbound_port, 30000);
        assert_eq!(lan_item.inbound_kind, "group");
        assert_eq!(lan_item.group_name.as_deref(), Some("香港优选"));
        assert_eq!(lan_item.node_display_name, "香港 BGP-02");
        assert_eq!(lan_item.subscription_name.as_deref(), Some("上游源A"));

        // Tick 2 (+1s): lan-1 grows by +200 up / +1000 down; probe-1 & local-user-1 close
        let t1 = t0 + Duration::from_secs(1);
        let resp2 = MihomoConnectionsResponse {
            download_total: 2000,
            upload_total: 400,
            memory: 10_000,
            connections: vec![make_conn(
                "lan-1",
                "192.168.1.25",
                30000,
                "listener_30000",
                "api.openai.com",
                vec!["A01__HK02__9ab12c34", "GRP__11111111"],
                300,
                1500,
                &start_str,
            )],
        };
        collector.process_sample(resp2, base_ms + 1000, t1, true, hc, 1000);

        let snap2 = collector.snapshot.read().unwrap().clone();
        assert_eq!(snap2.active_count, 1);
        assert_eq!(snap2.upload_speed_bps, 200);
        assert_eq!(snap2.download_speed_bps, 1000);

        // 9 transient poll failures must NOT archive lan-1
        for i in 1..10 {
            collector.handle_poll_failure(base_ms + 1000 + i * 1000, true, hc);
        }
        assert_eq!(collector.runtime.lock().unwrap().tracked.len(), 1);
        assert!(!collector.snapshot.read().unwrap().mihomo_available);

        // Shutdown flush should persist local-user-1 (queued) AND lan-1 (tracked), while probe-1 was filtered out!
        collector.flush_on_shutdown().await;

        let history = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter::default(),
                sort: ConnectionHistorySort::ClosedAtDesc,
                page: 1,
                page_size: 20,
            })
            .unwrap();
        assert_eq!(history.total, 2, "probe-1 must be filtered; local-user-1 and lan-1 kept");
        let ids: HashSet<String> = history.items.iter().map(|i| i.conn_id.clone()).collect();
        assert!(ids.contains("local-user-1"));
        assert!(ids.contains("lan-1"));
        assert!(!ids.contains("probe-1"));
    }

    #[test]
    fn test_transient_failure_threshold_and_queue_overflow() {
        let tmp = TempDir::new().unwrap();
        let cfg = AppConfig::for_test(tmp.path().to_path_buf(), 19992);
        cfg.ensure_dirs().unwrap();
        let db = Database::open(&cfg.db_path, "127.0.0.1").unwrap();
        let store = ConnectionLogStore::open(&cfg.connection_logs_db_path()).unwrap();
        let mihomo = Arc::new(MihomoManager::new(cfg.clone(), "secret".to_string()).unwrap());
        let collector = ConnectionCollector::new(db, mihomo, store);

        let t0 = Instant::now();
        let base_ms = Utc::now().timestamp_millis();
        let start_str = format_millis_rfc3339(base_ms - 1000);
        let hc = "http://cp.cloudflare.com/generate_204";

        // Pre-fill queue to MAX_PENDING_QUEUE - 1
        {
            let mut rt = collector.runtime.lock().unwrap();
            for i in 0..(MAX_PENDING_QUEUE - 1) {
                rt.pending_flush.push_back(NewConnectionLog {
                    conn_id: format!("pre-{}", i),
                    started_at_ms: base_ms - 1000,
                    closed_at_ms: base_ms,
                    duration_ms: 1000,
                    source_ip: "127.0.0.1".into(),
                    source_port: 1234,
                    inbound_port: 20001,
                    inbound_kind: "node".into(),
                    inbound_type: "HTTP".into(),
                    network: "tcp".into(),
                    target_host: "example.com".into(),
                    target_ip: "1.1.1.1".into(),
                    target_port: 443,
                    group_name: None,
                    node_mihomo_name: "DIRECT".into(),
                    node_display_name: "DIRECT".into(),
                    subscription_name: None,
                    chains: vec!["DIRECT".into()],
                    upload_bytes: 10,
                    download_bytes: 20,
                });
            }
        }

        // Track 2 active connections
        let resp = MihomoConnectionsResponse {
            download_total: 100,
            upload_total: 100,
            memory: 100,
            connections: vec![
                make_conn("a1", "192.168.1.2", 20001, "listener_20001", "a.com", vec!["DIRECT"], 10, 20, &start_str),
                make_conn("a2", "192.168.1.2", 20001, "listener_20001", "b.com", vec!["DIRECT"], 10, 20, &start_str),
            ],
        };
        collector.process_sample(resp, base_ms, t0, true, hc, 1000);

        // 10 consecutive failures trigger archival of both connections: 1 fits, 1 overflows & increments dropped_log_count
        for i in 1..=FAILURE_CLOSE_THRESHOLD {
            collector.handle_poll_failure(base_ms + (i as i64) * 1000, true, hc);
        }
        assert!(collector.runtime.lock().unwrap().tracked.is_empty());
        assert_eq!(collector.runtime.lock().unwrap().pending_flush.len(), MAX_PENDING_QUEUE);
        assert_eq!(collector.dropped_log_count(), 1);
    }
}
