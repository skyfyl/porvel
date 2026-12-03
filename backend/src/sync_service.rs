use crate::auth::{redact_error_message, redact_url, AuthManager};
use crate::db::Database;
use crate::diff_engine::{compute_subscription_diff, DiffAction, DiffPlan, DiffProtectionError};
use crate::error::{AppError, AppResult};
use crate::fetcher::{FetchError, FetchTestResult, SubscriptionFetcher};
use crate::mihomo::manager::SharedMihomoManager;
use crate::models::{NodeRow, SubscriptionRow, SyncRunRow, SystemSettings};
use crate::normalizer::{
    count_static_list_entries, parse_mihomo_yaml_proxies, parse_static_proxy_list,
};
use crate::port_allocator::{PortAllocator, StagedPortPlan};
use chrono::Utc;
use rusqlite::params;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

struct StagedSubscriptionApply {
    sub: SubscriptionRow,
    run_id: String,
    diff_plan: DiffPlan,
    summary_json: Option<String>,
    port_plan: StagedPortPlan,
    staged_runnable: Vec<(NodeRow, u16)>,
    missing_node_ids: Vec<String>,
    deleted_node_ids: Vec<String>,
    now_str: String,
}

struct RunningSubGuard {
    running_subs: Arc<Mutex<HashSet<String>>>,
    acquired: Vec<String>,
}

impl Drop for RunningSubGuard {
    fn drop(&mut self) {
        let mut set = self.running_subs.lock().unwrap();
        for id in &self.acquired {
            set.remove(id);
        }
    }
}

pub struct SyncService {
    db: Database,
    auth: Arc<AuthManager>,
    fetcher: SubscriptionFetcher,
    mihomo: SharedMihomoManager,
    running_subs: Arc<Mutex<HashSet<String>>>,
    write_lock: tokio::sync::Mutex<()>,
}

impl SyncService {
    pub fn new(
        db: Database,
        auth: Arc<AuthManager>,
        mihomo: SharedMihomoManager,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            auth,
            fetcher: SubscriptionFetcher::new()?,
            mihomo,
            running_subs: Arc::new(Mutex::new(HashSet::new())),
            write_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Tests a subscription's output URL, format, and YAML validity (or static_list parsing) without modifying any nodes.
    pub async fn test_subscription(&self, sub: &SubscriptionRow) -> FetchTestResult {
        if sub.source_type == "static_list" {
            let line_count = count_static_list_entries(&sub.sub_store_ref);
            let parsed =
                parse_static_proxy_list(&sub.sub_store_ref, &sub.static_default_protocol);
            let ok = !parsed.nodes.is_empty();
            let (error_code, error_message) = if ok {
                (None, None)
            } else {
                let first_reason = parsed
                    .invalid_lines
                    .first()
                    .map(|l| format!("Line {}: {}", l.line, l.reason))
                    .unwrap_or_else(|| "静态代理列表为空或无有效条目".to_string());
                (Some("STATIC_LIST_EMPTY".to_string()), Some(first_reason))
            };
            return FetchTestResult {
                ok,
                resolved_url_redacted: format!("static_list ({} entries)", line_count),
                http_status: None,
                content_type: Some("text/plain".to_string()),
                byte_size: sub.sub_store_ref.len(),
                proxy_count: parsed.nodes.len(),
                protocols: parsed.protocols,
                error_code,
                error_message,
            };
        }

        let settings = match self.db.get_settings() {
            Ok(s) => s,
            Err(e) => {
                return FetchTestResult {
                    ok: false,
                    resolved_url_redacted: redact_url(&sub.sub_store_ref),
                    http_status: None,
                    content_type: None,
                    byte_size: 0,
                    proxy_count: 0,
                    protocols: BTreeMap::new(),
                    error_code: Some("SETTINGS_ERROR".to_string()),
                    error_message: Some(e.to_string()),
                };
            }
        };

        let resolved_redacted = SubscriptionFetcher::resolve_url(
            &sub.source_type,
            &sub.sub_store_ref,
            &settings.sub_store_base_url,
        )
        .map(|u| redact_url(u.as_str()))
        .unwrap_or_else(|_| redact_url(&sub.sub_store_ref));

        match self
            .fetcher
            .fetch_yaml(
                &sub.source_type,
                &sub.sub_store_ref,
                &settings.sub_store_base_url,
            )
            .await
        {
            Ok((yaml_text, status, content_type)) => {
                let byte_size = yaml_text.len();
                match parse_mihomo_yaml_proxies(&yaml_text) {
                    Ok(nodes) => {
                        let mut protocols = BTreeMap::new();
                        for n in &nodes {
                            *protocols.entry(n.protocol.clone()).or_insert(0) += 1;
                        }
                        FetchTestResult {
                            ok: true,
                            resolved_url_redacted: resolved_redacted,
                            http_status: Some(status),
                            content_type,
                            byte_size,
                            proxy_count: nodes.len(),
                            protocols,
                            error_code: None,
                            error_message: None,
                        }
                    }
                    Err(pe) => FetchTestResult {
                        ok: false,
                        resolved_url_redacted: resolved_redacted,
                        http_status: Some(status),
                        content_type,
                        byte_size,
                        proxy_count: 0,
                        protocols: BTreeMap::new(),
                        error_code: Some(pe.code),
                        error_message: Some(pe.message),
                    },
                }
            }
            Err(fe) => FetchTestResult {
                ok: false,
                resolved_url_redacted: resolved_redacted,
                http_status: None,
                content_type: None,
                byte_size: 0,
                proxy_count: 0,
                protocols: BTreeMap::new(),
                error_code: Some(fe.code),
                error_message: Some(fe.message),
            },
        }
    }

    /// Starts an asynchronous single-airport sync run and returns its sync_run_id immediately.
    pub fn spawn_single_sync(
        self: &Arc<Self>,
        subscription_id: String,
        trigger_type: String,
        mode: String,
        force_apply: bool,
    ) -> AppResult<String> {
        let sub = self
            .db
            .get_subscription(&subscription_id)?
            .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;
        if sub.deleted_at.is_some() {
            return Err(AppError::bad_request(
                "SUBSCRIPTION_DELETED",
                "该上游源已被软删除，无法同步",
            ));
        }

        {
            let mut running = self.running_subs.lock().unwrap();
            if !running.insert(subscription_id.clone()) {
                return Err(AppError::conflict(
                    "SYNC_ALREADY_RUNNING",
                    "该上游源正在同步中，请稍候",
                ));
            }
        }
        let guard = RunningSubGuard {
            running_subs: Arc::clone(&self.running_subs),
            acquired: vec![subscription_id],
        };

        let run_id = self
            .db
            .create_sync_run(Some(&sub.id), &trigger_type, &mode)?;

        let svc = Arc::clone(self);
        let run_id_clone = run_id.clone();
        tokio::spawn(async move {
            let _guard = guard;
            svc.execute_single_sync(sub, run_id_clone, mode, force_apply)
                .await;
        });

        Ok(run_id)
    }

    /// Runs a single-airport sync to completion (used by tests).
    pub async fn run_single_sync_blocking(
        self: &Arc<Self>,
        subscription_id: &str,
        trigger_type: &str,
        mode: &str,
        force_apply: bool,
    ) -> AppResult<SyncRunRow> {
        let sub = self
            .db
            .get_subscription(subscription_id)?
            .ok_or_else(|| AppError::not_found("SUBSCRIPTION_NOT_FOUND", "上游源不存在"))?;
        if sub.deleted_at.is_some() {
            return Err(AppError::bad_request(
                "SUBSCRIPTION_DELETED",
                "该上游源已被软删除，无法同步",
            ));
        }
        {
            let mut running = self.running_subs.lock().unwrap();
            if !running.insert(sub.id.clone()) {
                return Err(AppError::conflict(
                    "SYNC_ALREADY_RUNNING",
                    "该上游源正在同步中",
                ));
            }
        }
        let _guard = RunningSubGuard {
            running_subs: Arc::clone(&self.running_subs),
            acquired: vec![sub.id.clone()],
        };
        let run_id = self
            .db
            .create_sync_run(Some(&sub.id), trigger_type, mode)?;
        self.execute_single_sync(sub, run_id.clone(), mode.to_string(), force_apply)
            .await;

        self.db
            .get_sync_run(&run_id)?
            .ok_or_else(|| AppError::internal("同步记录未找到"))
    }

    /// Starts asynchronous sync for ALL enabled non-deleted subscriptions.
    /// Per-airport failure is strictly isolated (BR-005), and global Mihomo publish is strictly
    /// two-phase: DB commits happen ONLY after Mihomo validation and hot-reload succeed (Section 13.2/13.3).
    pub fn spawn_all_sync(
        self: &Arc<Self>,
        trigger_type: String,
        mode: String,
        force_apply: bool,
    ) -> AppResult<String> {
        let global_run_id = self.db.create_sync_run(None, &trigger_type, &mode)?;
        let svc = Arc::clone(self);
        let run_id_clone = global_run_id.clone();

        tokio::spawn(async move {
            svc.execute_all_sync(run_id_clone, trigger_type, mode, force_apply)
                .await;
        });

        Ok(global_run_id)
    }

    /// Runs sync-all to completion (useful for integration testing).
    pub async fn run_all_sync_blocking(
        self: &Arc<Self>,
        trigger_type: &str,
        mode: &str,
        force_apply: bool,
    ) -> AppResult<SyncRunRow> {
        let global_run_id = self.db.create_sync_run(None, trigger_type, mode)?;
        self.execute_all_sync(
            global_run_id.clone(),
            trigger_type.to_string(),
            mode.to_string(),
            force_apply,
        )
        .await;
        self.db
            .get_sync_run(&global_run_id)?
            .ok_or_else(|| AppError::internal("同步记录未找到"))
    }

    async fn execute_all_sync(
        self: &Arc<Self>,
        global_run_id: String,
        trigger_type: String,
        mode: String,
        force_apply: bool,
    ) {
        let subs = match self.db.list_subscriptions(false) {
            Ok(list) => list.into_iter().filter(|s| s.enabled).collect::<Vec<_>>(),
            Err(e) => {
                let _ = self.db.finish_sync_run(
                    &global_run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("DB_ERROR"),
                    Some(&redact_error_message(&e.to_string())),
                    None,
                    None,
                );
                return;
            }
        };

        if subs.is_empty() {
            let _ = self.db.finish_sync_run(
                &global_run_id,
                "succeeded",
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(r#"{"message":"没有已启用的上游源"}"#),
                None,
            );
            return;
        }

        let settings = match self.db.get_settings() {
            Ok(s) => s,
            Err(e) => {
                let _ = self.db.finish_sync_run(
                    &global_run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("SETTINGS_ERROR"),
                    Some(&redact_error_message(&e.to_string())),
                    None,
                    None,
                );
                return;
            }
        };

        // Acquire per-airport concurrency lock (Section 13.2: same airport cannot sync concurrently)
        let mut locked_subs = Vec::new();
        let mut acquired_ids = Vec::new();
        let mut failed_subs = Vec::new();
        let mut per_sub_results = Vec::new();

        {
            let mut running = self.running_subs.lock().unwrap();
            for sub in subs {
                if running.insert(sub.id.clone()) {
                    acquired_ids.push(sub.id.clone());
                    locked_subs.push(sub);
                } else {
                    failed_subs.push(format!("{}: 该上游源正在同步中", sub.name));
                    per_sub_results.push(serde_json::json!({
                        "subscription_id": sub.id,
                        "subscription_name": sub.name,
                        "status": "failed",
                        "error_code": "SYNC_ALREADY_RUNNING",
                        "error_message": "该上游源正在同步中，已跳过"
                    }));
                }
            }
        }
        let _sub_guard = RunningSubGuard {
            running_subs: Arc::clone(&self.running_subs),
            acquired: acquired_ids,
        };

        // Fetch all locked subscriptions concurrently (isolated; static_list skips remote HTTP/SSRF)
        let mut fetch_handles = Vec::new();
        for sub in locked_subs {
            let base_url = settings.sub_store_base_url.clone();
            let svc = Arc::clone(self);
            fetch_handles.push(tokio::spawn(async move {
                let fetched = if sub.source_type == "static_list" {
                    Ok((sub.sub_store_ref.clone(), 200u16, Some("text/plain".to_string())))
                } else {
                    svc.fetcher
                        .fetch_yaml(&sub.source_type, &sub.sub_store_ref, &base_url)
                        .await
                };
                (sub, fetched)
            }));
        }

        let mut fetched_list = Vec::new();
        for h in fetch_handles {
            if let Ok(item) = h.await {
                fetched_list.push(item);
            }
        }

        // Serialize staging, Mihomo publish, and DB commit under write_lock
        let _write_guard = self.write_lock.lock().await;
        let settings = match self.db.get_settings() {
            Ok(s) => s,
            Err(e) => {
                let _ = self.db.finish_sync_run(
                    &global_run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("SETTINGS_ERROR"),
                    Some(&redact_error_message(&e.to_string())),
                    None,
                    None,
                );
                return;
            }
        };

        let owned_ports = self.mihomo.active_ports_snapshot();
        let mut extra_reserved_ports: HashSet<u16> = HashSet::new();
        let mut staged_list: Vec<StagedSubscriptionApply> = Vec::new();
        let mut dry_run_succeeded = 0usize;

        let mut total_source = 0i64;
        let mut total_added = 0i64;
        let mut total_mod = 0i64;
        let mut total_ren = 0i64;
        let mut total_miss = 0i64;
        let mut total_rec = 0i64;
        let mut total_del = 0i64;
        let mut total_incomp = 0i64;
        let mut total_amb = 0i64;

        for (sub, fetched) in fetched_list {
            let sub_run_id = match self
                .db
                .create_sync_run(Some(&sub.id), &trigger_type, &mode)
            {
                Ok(id) => id,
                Err(_) => continue,
            };

            match self.prepare_staged_subscription(
                &sub,
                &sub_run_id,
                fetched,
                &mode,
                force_apply,
                &settings,
                &owned_ports,
                &mut extra_reserved_ports,
            ) {
                Ok(Some(staged)) => {
                    staged_list.push(staged);
                }
                Ok(None) => {
                    // Dry-run already recorded succeeded
                    if let Ok(Some(run)) = self.db.get_sync_run(&sub_run_id) {
                        dry_run_succeeded += 1;
                        total_source += run.source_node_count;
                        total_added += run.added_count;
                        total_mod += run.modified_count;
                        total_ren += run.renamed_count;
                        total_miss += run.missing_count;
                        total_rec += run.recovered_count;
                        total_del += run.deleted_count;
                        total_incomp += run.incompatible_count;
                        total_amb += run.ambiguous_count;
                        per_sub_results.push(serde_json::json!({
                            "subscription_id": sub.id,
                            "subscription_name": sub.name,
                            "sync_run_id": sub_run_id,
                            "status": "succeeded",
                            "source_node_count": run.source_node_count
                        }));
                    }
                }
                Err((code, msg)) => {
                    failed_subs.push(format!("{}: {}", sub.name, msg));
                    per_sub_results.push(serde_json::json!({
                        "subscription_id": sub.id,
                        "subscription_name": sub.name,
                        "sync_run_id": sub_run_id,
                        "status": "failed",
                        "error_code": code,
                        "error_message": msg
                    }));
                }
            }
        }

        let mut succeeded_subs = dry_run_succeeded;
        let mut last_rev_id: Option<String> = None;
        let mut publish_err: Option<(String, String)> = None;

        if mode == "apply" && !staged_list.is_empty() {
            // Merge staged succeeding airports with all OTHER airports' committed runnable nodes from DB
            let staged_sub_ids: HashSet<String> =
                staged_list.iter().map(|s| s.sub.id.clone()).collect();
            let mut combined_runnable = match self.db.get_runnable_nodes_with_ports() {
                Ok(rows) => rows
                    .into_iter()
                    .filter(|(n, _)| !staged_sub_ids.contains(&n.subscription_id))
                    .collect::<Vec<_>>(),
                Err(e) => {
                    let msg = redact_error_message(&e.to_string());
                    publish_err = Some(("DB_ERROR".to_string(), msg));
                    Vec::new()
                }
            };

            if publish_err.is_none() {
                for st in &staged_list {
                    if st.sub.enabled && st.sub.deleted_at.is_none() {
                        combined_runnable.extend(st.staged_runnable.clone());
                    }
                }
                combined_runnable.sort_by_key(|(_, port)| *port);

                let (pu, pp) = self.auth.proxy_credentials();
                let mihomo_secret = self.auth.mihomo_secret();

                // Phase 2: Validate & Apply candidate to Mihomo BEFORE committing DB!
                match self
                    .mihomo
                    .publish_candidate(
                        &self.db,
                        &mut combined_runnable,
                        &settings,
                        &mihomo_secret,
                        &pu,
                        &pp,
                        true,
                    )
                    .await
                {
                    Ok(outcome) => {
                        let isolated_set: HashSet<String> = outcome
                            .isolated_incompatible_node_ids
                            .iter()
                            .cloned()
                            .collect();
                        let iso_reason = outcome
                            .isolation_reason
                            .as_deref()
                            .unwrap_or("Mihomo 配置校验不兼容");
                        last_rev_id = Some(outcome.revision.id.clone());

                        // Mark any pre-existing isolated nodes from untouched airports as INCOMPATIBLE
                        let staged_node_ids: HashSet<String> = staged_list
                            .iter()
                            .flat_map(|s| s.staged_runnable.iter().map(|(n, _)| n.id.clone()))
                            .collect();
                        for nid in &isolated_set {
                            if !staged_node_ids.contains(nid) {
                                let _ = self.db.mark_node_incompatible(nid, iso_reason);
                            }
                        }

                        // Now commit each staged airport atomically to SQLite!
                        for st in staged_list {
                            let sub_iso_count = st
                                .staged_runnable
                                .iter()
                                .filter(|(n, _)| isolated_set.contains(&n.id))
                                .count() as i64;
                            match self.commit_staged_subscription(
                                &st,
                                &settings,
                                &isolated_set,
                                iso_reason,
                            ) {
                                Ok(()) => {
                                    succeeded_subs += 1;
                                    let _ = self.db.update_subscription_sync_status(
                                        &st.sub.id,
                                        true,
                                        Some(st.diff_plan.summary.source_node_count as i64),
                                        None,
                                        None,
                                    );
                                    let _ = self.db.finish_sync_run(
                                        &st.run_id,
                                        "succeeded",
                                        st.diff_plan.summary.source_node_count as i64,
                                        st.diff_plan.summary.added as i64,
                                        st.diff_plan.summary.modified as i64,
                                        st.diff_plan.summary.renamed as i64,
                                        st.diff_plan.summary.missing as i64,
                                        st.diff_plan.summary.recovered as i64,
                                        st.diff_plan.summary.deleted as i64,
                                        st.diff_plan.summary.incompatible as i64 + sub_iso_count,
                                        st.diff_plan.summary.ambiguous as i64,
                                        None,
                                        None,
                                        st.summary_json.as_deref(),
                                        last_rev_id.as_deref(),
                                    );
                                    total_source += st.diff_plan.summary.source_node_count as i64;
                                    total_added += st.diff_plan.summary.added as i64;
                                    total_mod += st.diff_plan.summary.modified as i64;
                                    total_ren += st.diff_plan.summary.renamed as i64;
                                    total_miss += st.diff_plan.summary.missing as i64;
                                    total_rec += st.diff_plan.summary.recovered as i64;
                                    total_del += st.diff_plan.summary.deleted as i64;
                                    total_incomp +=
                                        st.diff_plan.summary.incompatible as i64 + sub_iso_count;
                                    total_amb += st.diff_plan.summary.ambiguous as i64;
                                    per_sub_results.push(serde_json::json!({
                                        "subscription_id": st.sub.id,
                                        "subscription_name": st.sub.name,
                                        "sync_run_id": st.run_id,
                                        "status": "succeeded",
                                        "summary": st.diff_plan.summary
                                    }));
                                }
                                Err(e) => {
                                    let msg = redact_error_message(&e.to_string());
                                    let _ = self.db.update_subscription_sync_status(
                                        &st.sub.id,
                                        false,
                                        None,
                                        Some("DB_COMMIT_FAILED"),
                                        Some(&msg),
                                    );
                                    let _ = self.db.finish_sync_run(
                                        &st.run_id,
                                        "failed",
                                        st.diff_plan.summary.source_node_count as i64,
                                        0,
                                        0,
                                        0,
                                        0,
                                        0,
                                        0,
                                        0,
                                        0,
                                        Some("DB_COMMIT_FAILED"),
                                        Some(&msg),
                                        st.summary_json.as_deref(),
                                        None,
                                    );
                                    failed_subs.push(format!("{}: {}", st.sub.name, msg));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        // Publish failed & rolled back: DO NOT commit any staged airport to DB!
                        let msg = redact_error_message(&e.to_string());
                        publish_err = Some(("MIHOMO_PUBLISH_FAILED".to_string(), msg.clone()));
                        for st in staged_list {
                            let _ = self.db.update_subscription_sync_status(
                                &st.sub.id,
                                false,
                                None,
                                Some("MIHOMO_PUBLISH_FAILED"),
                                Some(&msg),
                            );
                            let _ = self.db.finish_sync_run(
                                &st.run_id,
                                "failed",
                                st.diff_plan.summary.source_node_count as i64,
                                0,
                                0,
                                0,
                                0,
                                0,
                                0,
                                0,
                                0,
                                Some("MIHOMO_PUBLISH_FAILED"),
                                Some(&msg),
                                st.summary_json.as_deref(),
                                None,
                            );
                            per_sub_results.push(serde_json::json!({
                                "subscription_id": st.sub.id,
                                "subscription_name": st.sub.name,
                                "sync_run_id": st.run_id,
                                "status": "failed",
                                "error_code": "MIHOMO_PUBLISH_FAILED",
                                "error_message": msg
                            }));
                        }
                    }
                }
            }
        }

        let final_status = if publish_err.is_some() {
            "failed"
        } else if failed_subs.is_empty() {
            "succeeded"
        } else if succeeded_subs > 0 {
            "partial"
        } else {
            "failed"
        };

        let (err_code, err_msg) = if let Some((c, m)) = publish_err {
            (Some(c), Some(m))
        } else if !failed_subs.is_empty() {
            (
                Some("PARTIAL_SYNC_FAILURE".to_string()),
                Some(failed_subs.join("; ")),
            )
        } else {
            (None, None)
        };

        let summary_json = serde_json::to_string(&serde_json::json!({
            "subscriptions": per_sub_results
        }))
        .ok();

        let _ = self.db.finish_sync_run(
            &global_run_id,
            final_status,
            total_source,
            total_added,
            total_mod,
            total_ren,
            total_miss,
            total_rec,
            total_del,
            total_incomp,
            total_amb,
            err_code.as_deref(),
            err_msg.as_deref(),
            summary_json.as_deref(),
            last_rev_id.as_deref(),
        );
    }

    async fn execute_single_sync(
        &self,
        sub: SubscriptionRow,
        run_id: String,
        mode: String,
        force_apply: bool,
    ) {
        let settings = match self.db.get_settings() {
            Ok(s) => s,
            Err(e) => {
                let _ = self.db.finish_sync_run(
                    &run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("SETTINGS_ERROR"),
                    Some(&redact_error_message(&e.to_string())),
                    None,
                    None,
                );
                return;
            }
        };

        let fetched = if sub.source_type == "static_list" {
            Ok((sub.sub_store_ref.clone(), 200u16, Some("text/plain".to_string())))
        } else {
            self.fetcher
                .fetch_yaml(
                    &sub.source_type,
                    &sub.sub_store_ref,
                    &settings.sub_store_base_url,
                )
                .await
        };

        let _write_guard = self.write_lock.lock().await;
        let settings = match self.db.get_settings() {
            Ok(s) => s,
            Err(e) => {
                let _ = self.db.finish_sync_run(
                    &run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("SETTINGS_ERROR"),
                    Some(&redact_error_message(&e.to_string())),
                    None,
                    None,
                );
                return;
            }
        };

        let owned_ports = self.mihomo.active_ports_snapshot();
        let mut extra_reserved = HashSet::new();

        let staged = match self.prepare_staged_subscription(
            &sub,
            &run_id,
            fetched,
            &mode,
            force_apply,
            &settings,
            &owned_ports,
            &mut extra_reserved,
        ) {
            Ok(Some(st)) => st,
            Ok(None) => return, // dry_run completed
            Err(_) => return,   // failure already recorded
        };

        // Build full candidate runnable list: all OTHER airports from DB + this airport's staged runnable nodes
        let mut combined_runnable = match self.db.get_runnable_nodes_with_ports() {
            Ok(rows) => rows
                .into_iter()
                .filter(|(n, _)| n.subscription_id != sub.id)
                .collect::<Vec<_>>(),
            Err(e) => {
                let msg = redact_error_message(&e.to_string());
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("DB_ERROR"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    &run_id,
                    "failed",
                    staged.diff_plan.summary.source_node_count as i64,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("DB_ERROR"),
                    Some(&msg),
                    staged.summary_json.as_deref(),
                    None,
                );
                return;
            }
        };

        if sub.enabled && sub.deleted_at.is_none() {
            combined_runnable.extend(staged.staged_runnable.clone());
        }
        combined_runnable.sort_by_key(|(_, port)| *port);

        let (pu, pp) = self.auth.proxy_credentials();
        let mihomo_secret = self.auth.mihomo_secret();

        // Phase 2: Validate & Apply Mihomo candidate BEFORE committing DB!
        let outcome = match self
            .mihomo
            .publish_candidate(
                &self.db,
                &mut combined_runnable,
                &settings,
                &mihomo_secret,
                &pu,
                &pp,
                true,
            )
            .await
        {
            Ok(out) => out,
            Err(e) => {
                let msg = redact_error_message(&e.to_string());
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("MIHOMO_PUBLISH_FAILED"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    &run_id,
                    "failed",
                    staged.diff_plan.summary.source_node_count as i64,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("MIHOMO_PUBLISH_FAILED"),
                    Some(&msg),
                    staged.summary_json.as_deref(),
                    None,
                );
                return;
            }
        };

        let isolated_set: HashSet<String> = outcome
            .isolated_incompatible_node_ids
            .iter()
            .cloned()
            .collect();
        let iso_reason = outcome
            .isolation_reason
            .as_deref()
            .unwrap_or("Mihomo 配置校验不兼容");
        let sub_iso_count = staged
            .staged_runnable
            .iter()
            .filter(|(n, _)| isolated_set.contains(&n.id))
            .count() as i64;

        // Also mark any pre-existing isolated nodes from other airports if encountered
        let staged_ids: HashSet<String> = staged
            .staged_runnable
            .iter()
            .map(|(n, _)| n.id.clone())
            .collect();
        for nid in &isolated_set {
            if !staged_ids.contains(nid) {
                let _ = self.db.mark_node_incompatible(nid, iso_reason);
            }
        }

        // Phase 3: Commit DB atomically AFTER Mihomo apply succeeded
        if let Err(e) = self.commit_staged_subscription(&staged, &settings, &isolated_set, iso_reason)
        {
            let msg = redact_error_message(&e.to_string());
            let _ = self.db.update_subscription_sync_status(
                &sub.id,
                false,
                None,
                Some("DB_COMMIT_FAILED"),
                Some(&msg),
            );
            let _ = self.db.finish_sync_run(
                &run_id,
                "failed",
                staged.diff_plan.summary.source_node_count as i64,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                Some("DB_COMMIT_FAILED"),
                Some(&msg),
                staged.summary_json.as_deref(),
                None,
            );
            return;
        }

        let _ = self.db.update_subscription_sync_status(
            &sub.id,
            true,
            Some(staged.diff_plan.summary.source_node_count as i64),
            None,
            None,
        );
        let _ = self.db.finish_sync_run(
            &run_id,
            "succeeded",
            staged.diff_plan.summary.source_node_count as i64,
            staged.diff_plan.summary.added as i64,
            staged.diff_plan.summary.modified as i64,
            staged.diff_plan.summary.renamed as i64,
            staged.diff_plan.summary.missing as i64,
            staged.diff_plan.summary.recovered as i64,
            staged.diff_plan.summary.deleted as i64,
            staged.diff_plan.summary.incompatible as i64 + sub_iso_count,
            staged.diff_plan.summary.ambiguous as i64,
            None,
            None,
            staged.summary_json.as_deref(),
            Some(&outcome.revision.id),
        );
    }

    /// Parses fetched YAML, runs DiffEngine, and prepares an in-memory staged node/port plan
    /// without mutating `nodes` or `port_allocations` in SQLite.
    /// Returns `Ok(None)` when `mode != "apply"` (dry_run already recorded).
    #[allow(clippy::too_many_arguments)]
    fn prepare_staged_subscription(
        &self,
        sub: &SubscriptionRow,
        run_id: &str,
        fetched: Result<(String, u16, Option<String>), FetchError>,
        mode: &str,
        force_apply: bool,
        settings: &SystemSettings,
        owned_ports: &HashSet<u16>,
        extra_reserved_ports: &mut HashSet<u16>,
    ) -> Result<Option<StagedSubscriptionApply>, (String, String)> {
        let (yaml_text, _, _) = match fetched {
            Ok(v) => v,
            Err(fe) => {
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some(&fe.code),
                    Some(&fe.message),
                );
                let _ = self.db.finish_sync_run(
                    run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some(&fe.code),
                    Some(&fe.message),
                    None,
                    None,
                );
                return Err((fe.code, fe.message));
            }
        };

        let incoming_nodes = if sub.source_type == "static_list" {
            let parsed = parse_static_proxy_list(&yaml_text, &sub.static_default_protocol);
            if parsed.nodes.is_empty() && !parsed.invalid_lines.is_empty() {
                let first = &parsed.invalid_lines[0];
                let msg = format!(
                    "静态代理列表解析失败（共 {} 行无效，首个错误：第 {} 行 {}）",
                    parsed.invalid_lines.len(),
                    first.line,
                    first.reason
                );
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("STATIC_LIST_PARSE_FAILED"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("STATIC_LIST_PARSE_FAILED"),
                    Some(&msg),
                    None,
                    None,
                );
                return Err(("STATIC_LIST_PARSE_FAILED".to_string(), msg));
            }
            parsed.nodes
        } else {
            match parse_mihomo_yaml_proxies(&yaml_text) {
                Ok(n) => n,
                Err(pe) => {
                    let _ = self.db.update_subscription_sync_status(
                        &sub.id,
                        false,
                        None,
                        Some(&pe.code),
                        Some(&pe.message),
                    );
                    let _ = self.db.finish_sync_run(
                        run_id,
                        "failed",
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        Some(&pe.code),
                        Some(&pe.message),
                        None,
                        None,
                    );
                    return Err((pe.code, pe.message));
                }
            }
        };

        let existing_nodes = self
            .db
            .get_nodes_by_subscription(&sub.id)
            .map_err(|e| ("DB_ERROR".to_string(), redact_error_message(&e.to_string())))?;

        let now = Utc::now();
        let diff_plan = match compute_subscription_diff(
            &sub.short_code,
            &existing_nodes,
            &incoming_nodes,
            settings.delete_grace_hours,
            settings.drop_protection_threshold_pct,
            force_apply,
            now,
        ) {
            Ok(plan) => plan,
            Err(DiffProtectionError::EmptyResult { existing_active }) => {
                let msg = format!(
                    "空结果保护触发：原有上游源包含 {} 个活跃节点，本次返回 0 个节点，已拒绝清空（旧快照保持不变）",
                    existing_active
                );
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("EMPTY_RESULT_PROTECTED"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    run_id,
                    "failed",
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("EMPTY_RESULT_PROTECTED"),
                    Some(&msg),
                    None,
                    None,
                );
                return Err(("EMPTY_RESULT_PROTECTED".to_string(), msg));
            }
            Err(DiffProtectionError::SuddenDrop {
                existing_active,
                incoming_count,
                drop_pct,
                threshold_pct,
            }) => {
                let msg = format!(
                    "节点骤减保护触发：活跃节点从 {} 降至 {}（降幅 {}% 超过阈值 {}%），需管理员开启强制应用确认",
                    existing_active, incoming_count, drop_pct, threshold_pct
                );
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("SUDDEN_DROP_PROTECTED"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    run_id,
                    "failed",
                    incoming_count as i64,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("SUDDEN_DROP_PROTECTED"),
                    Some(&msg),
                    None,
                    None,
                );
                return Err(("SUDDEN_DROP_PROTECTED".to_string(), msg));
            }
        };

        let summary_json = serde_json::to_string(&diff_plan.summary).ok();

        if mode != "apply" {
            let _ = self.db.finish_sync_run(
                run_id,
                "succeeded",
                diff_plan.summary.source_node_count as i64,
                diff_plan.summary.added as i64,
                diff_plan.summary.modified as i64,
                diff_plan.summary.renamed as i64,
                diff_plan.summary.missing as i64,
                diff_plan.summary.recovered as i64,
                diff_plan.summary.deleted as i64,
                diff_plan.summary.incompatible as i64,
                diff_plan.summary.ambiguous as i64,
                None,
                None,
                summary_json.as_deref(),
                None,
            );
            return Ok(None);
        }

        // Build staged post-diff NodeRows & port requirements purely in memory
        let now_str = now.to_rfc3339();
        let existing_by_id: HashMap<String, NodeRow> = existing_nodes
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();

        let mut need_port_node_ids = Vec::new();
        let mut missing_node_ids = Vec::new();
        let mut deleted_node_ids = Vec::new();
        let mut staged_active_enabled_nodes: Vec<NodeRow> = Vec::new();

        for action in &diff_plan.actions {
            match action {
                DiffAction::Add {
                    new_id,
                    logical_key,
                    mihomo_name,
                    node,
                    status,
                } => {
                    if status == "ACTIVE" {
                        need_port_node_ids.push(new_id.clone());
                        staged_active_enabled_nodes.push(NodeRow {
                            id: new_id.clone(),
                            subscription_id: sub.id.clone(),
                            source_node_id: node.source_node_id.clone(),
                            logical_key: logical_key.clone(),
                            config_fingerprint: node.config_fingerprint.clone(),
                            display_name: node.display_name.clone(),
                            mihomo_name: mihomo_name.clone(),
                            protocol: node.protocol.clone(),
                            server: node.server.clone(),
                            server_port: node.server_port,
                            normalized_config: node.normalized_config_json.clone(),
                            incompatible_reason: node.incompatible_reason.clone(),
                            status: status.clone(),
                            enabled: true,
                            first_seen_at: now_str.clone(),
                            last_seen_at: now_str.clone(),
                            missing_since: None,
                            deleted_at: None,
                            created_at: now_str.clone(),
                            updated_at: now_str.clone(),
                        });
                    }
                }
                DiffAction::Unchanged {
                    existing_id,
                    existing_status,
                    ..
                } => {
                    if existing_status == "ACTIVE" {
                        need_port_node_ids.push(existing_id.clone());
                        if let Some(ex) = existing_by_id.get(existing_id) {
                            if ex.enabled {
                                staged_active_enabled_nodes.push(ex.clone());
                            }
                        }
                    }
                }
                DiffAction::Renamed {
                    existing_id,
                    existing_status,
                    node,
                    ..
                } => {
                    if existing_status == "ACTIVE" {
                        need_port_node_ids.push(existing_id.clone());
                        if let Some(ex) = existing_by_id.get(existing_id) {
                            let mut row = ex.clone();
                            row.display_name = node.display_name.clone();
                            if row.enabled {
                                staged_active_enabled_nodes.push(row);
                            }
                        }
                    }
                }
                DiffAction::Modified {
                    existing_id,
                    node,
                    new_status,
                    ..
                }
                | DiffAction::Recovered {
                    existing_id,
                    node,
                    new_status,
                    ..
                } => {
                    if new_status == "ACTIVE" {
                        need_port_node_ids.push(existing_id.clone());
                        if let Some(ex) = existing_by_id.get(existing_id) {
                            let mut row = ex.clone();
                            row.display_name = node.display_name.clone();
                            row.config_fingerprint = node.config_fingerprint.clone();
                            row.protocol = node.protocol.clone();
                            row.server = node.server.clone();
                            row.server_port = node.server_port;
                            row.normalized_config = node.normalized_config_json.clone();
                            row.incompatible_reason = node.incompatible_reason.clone();
                            row.status = new_status.clone();
                            if row.enabled {
                                staged_active_enabled_nodes.push(row);
                            }
                        }
                    }
                }
                DiffAction::MarkMissing { existing_id, .. } => {
                    missing_node_ids.push(existing_id.clone());
                }
                DiffAction::MarkDeleted { existing_id, .. } => {
                    deleted_node_ids.push(existing_id.clone());
                }
            }
        }

        let port_plan = match PortAllocator::plan_ports_in_memory(
            &self.db,
            settings,
            &need_port_node_ids,
            owned_ports,
            extra_reserved_ports,
        ) {
            Ok(p) => p,
            Err(e) => {
                let msg = redact_error_message(&e.to_string());
                let _ = self.db.update_subscription_sync_status(
                    &sub.id,
                    false,
                    None,
                    Some("PORT_ALLOCATION_FAILED"),
                    Some(&msg),
                );
                let _ = self.db.finish_sync_run(
                    run_id,
                    "failed",
                    diff_plan.summary.source_node_count as i64,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    Some("PORT_ALLOCATION_FAILED"),
                    Some(&msg),
                    summary_json.as_deref(),
                    None,
                );
                return Err(("PORT_ALLOCATION_FAILED".to_string(), msg));
            }
        };

        let mut staged_runnable = Vec::with_capacity(staged_active_enabled_nodes.len());
        for node in staged_active_enabled_nodes {
            if let Some(&port) = port_plan.node_ports.get(&node.id) {
                staged_runnable.push((node, port));
            }
        }

        Ok(Some(StagedSubscriptionApply {
            sub: sub.clone(),
            run_id: run_id.to_string(),
            diff_plan,
            summary_json,
            port_plan,
            staged_runnable,
            missing_node_ids,
            deleted_node_ids,
            now_str,
        }))
    }

    fn commit_staged_subscription(
        &self,
        staged: &StagedSubscriptionApply,
        settings: &SystemSettings,
        isolated_bad_ids: &HashSet<String>,
        isolation_reason: &str,
    ) -> AppResult<()> {
        let subscription_id = &staged.sub.id;
        let run_id = &staged.run_id;
        let now_str = &staged.now_str;

        // Filter out any newly-isolated bad nodes from receiving allocated ports
        let mut final_node_ports: HashMap<String, u16> = HashMap::new();
        for (nid, &port) in &staged.port_plan.node_ports {
            if !isolated_bad_ids.contains(nid) {
                final_node_ports.insert(nid.clone(), port);
            }
        }

        self.db.with_conn(|conn| {
            let tx = conn.transaction()?;
            for action in &staged.diff_plan.actions {
                match action {
                    DiffAction::Add {
                        new_id,
                        logical_key,
                        mihomo_name,
                        node,
                        status,
                    } => {
                        let (eff_status, eff_reason) = if isolated_bad_ids.contains(new_id) {
                            ("INCOMPATIBLE", Some(isolation_reason))
                        } else {
                            (status.as_str(), node.incompatible_reason.as_deref())
                        };
                        tx.execute(
                            "INSERT INTO nodes (
                                id, subscription_id, source_node_id, logical_key, config_fingerprint,
                                display_name, mihomo_name, protocol, server, server_port,
                                normalized_config, incompatible_reason, status, enabled,
                                first_seen_at, last_seen_at, created_at, updated_at
                             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14, ?14, ?14, ?14)",
                            params![
                                new_id,
                                subscription_id,
                                &node.source_node_id,
                                logical_key,
                                &node.config_fingerprint,
                                &node.display_name,
                                mihomo_name,
                                &node.protocol,
                                &node.server,
                                node.server_port,
                                &node.normalized_config_json,
                                eff_reason,
                                eff_status,
                                now_str,
                            ],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                new_display_name, new_fingerprint, details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'ADDED', NULL, ?4, ?5, ?6, ?7, ?8)",
                            params![
                                Uuid::new_v4().to_string(),
                                new_id,
                                run_id,
                                eff_status,
                                &node.display_name,
                                &node.config_fingerprint,
                                format!("protocol={} server={}:{}", node.protocol, node.server, node.server_port),
                                now_str,
                            ],
                        )?;
                    }
                    DiffAction::Unchanged { existing_id, .. } => {
                        if isolated_bad_ids.contains(existing_id) {
                            tx.execute(
                                "UPDATE nodes SET status = 'INCOMPATIBLE', incompatible_reason = ?1, last_seen_at = ?2, missing_since = NULL, updated_at = ?2 WHERE id = ?3",
                                params![isolation_reason, now_str, existing_id],
                            )?;
                            tx.execute(
                                "INSERT INTO node_history (
                                    id, node_id, sync_run_id, event_type, old_status, new_status,
                                    details_redacted, created_at
                                 ) VALUES (?1, ?2, ?3, 'MARKED_INCOMPATIBLE', 'ACTIVE', 'INCOMPATIBLE', ?4, ?5)",
                                params![Uuid::new_v4().to_string(), existing_id, run_id, isolation_reason, now_str],
                            )?;
                        } else {
                            tx.execute(
                                "UPDATE nodes SET last_seen_at = ?1, missing_since = NULL, updated_at = ?1 WHERE id = ?2",
                                params![now_str, existing_id],
                            )?;
                        }
                    }
                    DiffAction::Renamed {
                        existing_id,
                        existing_status,
                        old_name,
                        node,
                    } => {
                        let new_st = if isolated_bad_ids.contains(existing_id) {
                            "INCOMPATIBLE"
                        } else {
                            existing_status.as_str()
                        };
                        tx.execute(
                            "UPDATE nodes SET display_name = ?1, status = ?2, incompatible_reason = COALESCE(?3, incompatible_reason), last_seen_at = ?4, missing_since = NULL, updated_at = ?4 WHERE id = ?5",
                            params![
                                &node.display_name,
                                new_st,
                                if isolated_bad_ids.contains(existing_id) { Some(isolation_reason) } else { None },
                                now_str,
                                existing_id
                            ],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                old_display_name, new_display_name, old_fingerprint, new_fingerprint,
                                details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'RENAMED', ?4, ?5, ?6, ?7, ?8, ?8, '仅节点改名，保留原端口', ?9)",
                            params![
                                Uuid::new_v4().to_string(),
                                existing_id,
                                run_id,
                                existing_status,
                                new_st,
                                old_name,
                                &node.display_name,
                                &node.config_fingerprint,
                                now_str,
                            ],
                        )?;
                    }
                    DiffAction::Modified {
                        existing_id,
                        old_fingerprint,
                        old_name,
                        node,
                        new_status,
                    } => {
                        let (eff_status, eff_reason) = if isolated_bad_ids.contains(existing_id) {
                            ("INCOMPATIBLE", Some(isolation_reason))
                        } else {
                            (new_status.as_str(), node.incompatible_reason.as_deref())
                        };
                        tx.execute(
                            "UPDATE nodes SET
                                display_name = ?1, config_fingerprint = ?2, protocol = ?3,
                                server = ?4, server_port = ?5, normalized_config = ?6,
                                incompatible_reason = ?7, status = ?8,
                                last_seen_at = ?9, missing_since = NULL, updated_at = ?9
                             WHERE id = ?10",
                            params![
                                &node.display_name,
                                &node.config_fingerprint,
                                &node.protocol,
                                &node.server,
                                node.server_port,
                                &node.normalized_config_json,
                                eff_reason,
                                eff_status,
                                now_str,
                                existing_id,
                            ],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                old_display_name, new_display_name, old_fingerprint, new_fingerprint,
                                details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'MODIFIED', 'ACTIVE', ?4, ?5, ?6, ?7, ?8, '连接参数变更，保留原端口', ?9)",
                            params![
                                Uuid::new_v4().to_string(),
                                existing_id,
                                run_id,
                                eff_status,
                                old_name,
                                &node.display_name,
                                old_fingerprint,
                                &node.config_fingerprint,
                                now_str,
                            ],
                        )?;
                    }
                    DiffAction::Recovered {
                        existing_id,
                        old_name,
                        old_fingerprint,
                        node,
                        new_status,
                    } => {
                        let (eff_status, eff_reason) = if isolated_bad_ids.contains(existing_id) {
                            ("INCOMPATIBLE", Some(isolation_reason))
                        } else {
                            (new_status.as_str(), node.incompatible_reason.as_deref())
                        };
                        tx.execute(
                            "UPDATE nodes SET
                                display_name = ?1, config_fingerprint = ?2, protocol = ?3,
                                server = ?4, server_port = ?5, normalized_config = ?6,
                                incompatible_reason = ?7, status = ?8,
                                last_seen_at = ?9, missing_since = NULL, updated_at = ?9
                             WHERE id = ?10",
                            params![
                                &node.display_name,
                                &node.config_fingerprint,
                                &node.protocol,
                                &node.server,
                                node.server_port,
                                &node.normalized_config_json,
                                eff_reason,
                                eff_status,
                                now_str,
                                existing_id,
                            ],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                old_display_name, new_display_name, old_fingerprint, new_fingerprint,
                                details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'RECOVERED', 'MISSING', ?4, ?5, ?6, ?7, ?8, '宽限期内恢复原节点与端口', ?9)",
                            params![
                                Uuid::new_v4().to_string(),
                                existing_id,
                                run_id,
                                eff_status,
                                old_name,
                                &node.display_name,
                                old_fingerprint,
                                &node.config_fingerprint,
                                now_str,
                            ],
                        )?;
                    }
                    DiffAction::MarkMissing {
                        existing_id,
                        old_status,
                    } => {
                        tx.execute(
                            "UPDATE nodes SET status = 'MISSING', missing_since = COALESCE(missing_since, ?1), updated_at = ?1 WHERE id = ?2",
                            params![now_str, existing_id],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'MISSING', ?4, 'MISSING', '节点暂时消失，宽限期内保留端口', ?5)",
                            params![
                                Uuid::new_v4().to_string(),
                                existing_id,
                                run_id,
                                old_status,
                                now_str,
                            ],
                        )?;
                    }
                    DiffAction::MarkDeleted {
                        existing_id,
                        old_status,
                    } => {
                        tx.execute(
                            "UPDATE nodes SET status = 'DELETED', deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
                            params![now_str, existing_id],
                        )?;
                        tx.execute(
                            "INSERT INTO node_history (
                                id, node_id, sync_run_id, event_type, old_status, new_status,
                                details_redacted, created_at
                             ) VALUES (?1, ?2, ?3, 'DELETED', ?4, 'DELETED', '宽限期已满，释放端口', ?5)",
                            params![
                                Uuid::new_v4().to_string(),
                                existing_id,
                                run_id,
                                old_status,
                                now_str,
                            ],
                        )?;
                    }
                }
            }

            PortAllocator::commit_port_plan_in_tx(
                &tx,
                &final_node_ports,
                &staged.missing_node_ids,
                &staged.deleted_node_ids,
                &staged.port_plan.os_conflict_ports,
                settings.delete_grace_hours,
                now_str,
            )?;

            tx.commit()?;
            Ok(())
        })?;

        Ok(())
    }
}
