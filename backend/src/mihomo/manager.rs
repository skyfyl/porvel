use crate::auth::{redact_error_message, sha256_hex, AuthManager};
use crate::config::{set_file_permissions_0600, AppConfig};
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::mihomo::builder::{
    build_mihomo_config, build_mihomo_config_with_groups, BuiltMihomoConfig, GroupBuildSpec,
};
use crate::mihomo::client::MihomoClient;
use crate::models::{ConfigRevisionRow, NodeRow, ProxyGroupRow, SystemSettings};
use crate::port_allocator::PortAllocator;
use crate::proxy_groups::build_group_specs;
use chrono::Utc;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct MihomoRuntimeStatus {
    pub binary_path: String,
    pub binary_exists: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub controller_url: String,
    pub controller_healthy: bool,
    pub version: Option<String>,
    pub active_listener_count: usize,
    pub active_ports_sample: Vec<u16>,
    pub current_config_exists: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublishOutcome {
    pub revision: ConfigRevisionRow,
    pub isolated_incompatible_node_ids: Vec<String>,
    pub isolation_reason: Option<String>,
    pub skipped_group_names: Vec<String>,
    #[serde(skip_serializing)]
    pub group_member_counts: HashMap<String, i64>,
}

pub struct MihomoManager {
    cfg: AppConfig,
    client: MihomoClient,
    child: Mutex<Option<Child>>,
    active_ports: Mutex<HashSet<u16>>,
    publish_lock: tokio::sync::Mutex<()>,
}

impl MihomoManager {
    pub fn new(cfg: AppConfig, mihomo_secret: String) -> anyhow::Result<Self> {
        let client = MihomoClient::new(cfg.mihomo_controller_port, mihomo_secret)?;
        Ok(Self {
            cfg,
            client,
            child: Mutex::new(None),
            active_ports: Mutex::new(HashSet::new()),
            publish_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub fn client(&self) -> &MihomoClient {
        &self.client
    }

    pub fn active_ports_snapshot(&self) -> HashSet<u16> {
        self.active_ports.lock().unwrap().clone()
    }

    /// Runs `mihomo -t -d <dir> -f <file>` to validate a candidate config with the locked Mihomo binary.
    pub fn validate_config_file(&self, config_path: &Path) -> Result<(), String> {
        let abs_dir = self
            .cfg
            .mihomo_dir
            .canonicalize()
            .unwrap_or_else(|_| self.cfg.mihomo_dir.clone());
        let abs_file = config_path
            .canonicalize()
            .unwrap_or_else(|_| config_path.to_path_buf());

        let output = Command::new(&self.cfg.mihomo_binary)
            .arg("-t")
            .arg("-d")
            .arg(&abs_dir)
            .arg("-f")
            .arg(&abs_file)
            .output()
            .map_err(|e| format!("无法执行 Mihomo 二进制校验: {}", e))?;

        if output.status.success() {
            Ok(())
        } else {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let combined = format!("{}\n{}", stdout.trim(), stderr.trim());
            Err(redact_error_message(combined.trim()))
        }
    }

    /// Starts independent Mihomo process if not already running and healthy.
    pub async fn ensure_started(&self, db: &Database, auth: &AuthManager) -> anyhow::Result<()> {
        let current_path = self.cfg.current_config_path();
        // First check if our controller is already answering
        if self.client.version().await.is_ok() {
            self.refresh_active_ports_from_current_or_db(&current_path, db);
            return Ok(());
        }

        // Clean up any stale managed process
        self.stop_process();

        // Ensure current.yaml exists (if not, build from DB or minimal valid empty config)
        if !current_path.exists() {
            let settings = db.get_settings()?;
            let runnable = db.get_runnable_nodes_with_ports()?;
            let groups = db.list_enabled_proxy_groups().unwrap_or_default();
            let region_hints = db.get_node_region_hints().unwrap_or_default();
            let group_ports = db.get_all_group_ports().unwrap_or_default();
            let (group_specs, _) =
                build_group_specs(&groups, &runnable, &region_hints, &group_ports, &settings);
            let (pu, pp) = auth.proxy_credentials();
            let built = build_mihomo_config_with_groups(
                &runnable,
                &group_specs,
                &settings,
                self.cfg.mihomo_controller_port,
                &auth.mihomo_secret(),
                &pu,
                &pp,
            )?;
            write_file_atomic_0600(&current_path, &built.yaml_content)?;
            *self.active_ports.lock().unwrap() = built.listener_ports.into_iter().collect();
        } else {
            self.refresh_active_ports_from_current_or_db(&current_path, db);
        }

        // Validate before launching
        if let Err(err) = self.validate_config_file(&current_path) {
            tracing::error!(error = %err, "current.yaml failed mihomo -t on startup");
            return Err(anyhow::anyhow!("current.yaml 校验失败: {}", err));
        }

        self.spawn_process(&current_path)?;

        // Wait up to 8 seconds for controller to become healthy
        for _ in 0..32 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.client.version().await.is_ok() {
                return Ok(());
            }
        }

        Err(anyhow::anyhow!("独立 Mihomo 启动超时，Controller 未响应"))
    }

    fn refresh_active_ports_from_current_or_db(&self, current_path: &Path, db: &Database) {
        if let Ok(content) = std::fs::read_to_string(current_path) {
            let (_, ports) = extract_listen_and_ports_from_yaml(&content);
            *self.active_ports.lock().unwrap() = ports.into_iter().collect();
            return;
        }
        if let Ok(runnable) = db.get_runnable_nodes_with_ports() {
            let mut ports: HashSet<u16> = runnable.into_iter().map(|(_, p)| p).collect();
            if let Ok(gports) = db.get_all_group_ports() {
                ports.extend(gports.values().copied());
            }
            *self.active_ports.lock().unwrap() = ports;
        }
    }

    fn spawn_process(&self, config_path: &Path) -> anyhow::Result<()> {
        let abs_dir = self
            .cfg
            .mihomo_dir
            .canonicalize()
            .unwrap_or_else(|_| self.cfg.mihomo_dir.clone());
        let abs_file = config_path
            .canonicalize()
            .unwrap_or_else(|_| config_path.to_path_buf());

        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.cfg.mihomo_log_path())?;
        set_file_permissions_0600(&self.cfg.mihomo_log_path());
        let log_err = log_file.try_clone()?;

        let child = Command::new(&self.cfg.mihomo_binary)
            .arg("-d")
            .arg(&abs_dir)
            .arg("-f")
            .arg(&abs_file)
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err))
            .spawn()?;

        let pid = child.id();
        let _ = std::fs::write(self.cfg.mihomo_pid_path(), pid.to_string());
        *self.child.lock().unwrap() = Some(child);
        tracing::info!(pid = pid, "Started independent Mihomo process");
        Ok(())
    }

    pub fn stop_process(&self) {
        let mut guard = self.child.lock().unwrap();
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        // Also check PID file if a previous run left an orphaned managed mihomo
        if let Ok(pid_str) = std::fs::read_to_string(self.cfg.mihomo_pid_path()) {
            if let Ok(pid_u32) = pid_str.trim().parse::<u32>() {
                if pid_u32 > 0 {
                    // BR-009: Verify executable & full cmdline via cross-platform `sysinfo`
                    // belong to our managed standalone mihomo dir and never touch Clash Verge Rev.
                    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System, UpdateKind};
                    let sys_pid = Pid::from_u32(pid_u32);
                    let refresh_kind = ProcessRefreshKind::nothing()
                        .with_cmd(UpdateKind::Always)
                        .with_exe(UpdateKind::Always);
                    let mut sys = System::new();
                    sys.refresh_processes_specifics(
                        ProcessesToUpdate::Some(&[sys_pid]),
                        true,
                        refresh_kind,
                    );
                    if let Some(proc_info) = sys.process(sys_pid) {
                        let comm = proc_info
                            .exe()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_else(|| proc_info.name().to_string_lossy().into_owned());
                        let args = proc_info
                            .cmd()
                            .iter()
                            .map(|s| s.to_string_lossy())
                            .collect::<Vec<_>>()
                            .join(" ");
                        if is_managed_mihomo_process(&comm, &args, &self.cfg.mihomo_dir) {
                            let terminated = proc_info
                                .kill_with(Signal::Term)
                                .unwrap_or_else(|| proc_info.kill());
                            if terminated {
                                // Wait briefly for orphaned mihomo to release bound ports before restart
                                for _ in 0..15 {
                                    std::thread::sleep(Duration::from_millis(150));
                                    sys.refresh_processes_specifics(
                                        ProcessesToUpdate::Some(&[sys_pid]),
                                        true,
                                        ProcessRefreshKind::nothing(),
                                    );
                                    if sys.process(sys_pid).is_none() {
                                        break;
                                    }
                                }
                            }
                        } else if !args.trim().is_empty() || !comm.trim().is_empty() {
                            tracing::warn!(
                                pid = pid_u32,
                                "Skipping termination for PID in mihomo.pid because process does not match managed mihomo"
                            );
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(self.cfg.mihomo_pid_path());
        }
    }

    /// Two-phase config publish reading directly from committed DB state.
    pub async fn publish_from_db(
        &self,
        db: &Database,
        auth: &AuthManager,
        allow_isolate_bad_nodes: bool,
    ) -> AppResult<PublishOutcome> {
        let settings = db.get_settings()?;
        let mut runnable = db.get_runnable_nodes_with_ports()?;
        let (pu, pp) = auth.proxy_credentials();
        let outcome = self
            .publish_candidate(
                db,
                &mut runnable,
                &settings,
                &auth.mihomo_secret(),
                &pu,
                &pp,
                allow_isolate_bad_nodes,
            )
            .await?;

        // For DB-sourced manual reloads, mark any isolated bad nodes in DB after Mihomo apply succeeds
        if !outcome.isolated_incompatible_node_ids.is_empty() {
            let reason = outcome
                .isolation_reason
                .as_deref()
                .unwrap_or("Mihomo 配置校验不兼容");
            for nid in &outcome.isolated_incompatible_node_ids {
                let _ = db.mark_node_incompatible(nid, reason);
            }
        }
        let _ = db.update_group_member_counts(&outcome.group_member_counts);
        Ok(outcome)
    }

    /// Two-phase config publish on a caller-provided staged candidate runnable list + settings + credentials.
    /// Reads enabled proxy groups from DB and skips any invalid group so node updates are never blocked (Decision #7).
    #[allow(clippy::too_many_arguments)]
    pub async fn publish_candidate(
        &self,
        db: &Database,
        runnable: &mut Vec<(NodeRow, u16)>,
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        allow_isolate_bad_nodes: bool,
    ) -> AppResult<PublishOutcome> {
        self.publish_candidate_with_groups(
            db,
            runnable,
            settings,
            mihomo_secret,
            pu,
            pp,
            allow_isolate_bad_nodes,
            None,
            None,
            false,
        )
        .await
    }

    /// Two-phase config publish with explicit staged groups & group ports.
    /// When `strict_groups` is true (admin group CRUD), any group validation failure returns 422 `GROUP_CONFIG_INVALID`.
    /// When `strict_groups` is false (auto-sync / node updates), invalid groups are skipped with a warning/audit log.
    #[allow(clippy::too_many_arguments)]
    pub async fn publish_candidate_with_groups(
        &self,
        db: &Database,
        runnable: &mut Vec<(NodeRow, u16)>,
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        allow_isolate_bad_nodes: bool,
        staged_groups: Option<&[ProxyGroupRow]>,
        staged_group_ports: Option<&HashMap<String, u16>>,
        strict_groups: bool,
    ) -> AppResult<PublishOutcome> {
        self.publish_candidate_with_groups_and_commit(
            db,
            runnable,
            settings,
            mihomo_secret,
            pu,
            pp,
            allow_isolate_bad_nodes,
            staged_groups,
            staged_group_ports,
            strict_groups,
            |_outcome| Ok(()),
        )
        .await
    }

    /// Same as `publish_candidate_with_groups`, but runs `on_applied` while still holding
    /// `publish_lock` immediately after Mihomo applies the candidate config. This prevents any
    /// concurrent publisher (e.g., `SyncService`) from reading pre-commit DB rows and overwriting
    /// Mihomo's running config with stale group state.
    #[allow(clippy::too_many_arguments)]
    pub async fn publish_candidate_with_groups_and_commit<F>(
        &self,
        db: &Database,
        runnable: &mut Vec<(NodeRow, u16)>,
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        allow_isolate_bad_nodes: bool,
        staged_groups: Option<&[ProxyGroupRow]>,
        staged_group_ports: Option<&HashMap<String, u16>>,
        strict_groups: bool,
        on_applied: F,
    ) -> AppResult<PublishOutcome>
    where
        F: FnOnce(&PublishOutcome) -> AppResult<()>,
    {
        let _guard = self.publish_lock.lock().await;

        if settings.system_state == "degraded" {
            return Err(AppError::conflict(
                "SYSTEM_DEGRADED",
                "系统处于 degraded 状态（上次配置回滚异常），请人工检查并在系统设置恢复后再发布",
            ));
        }

        let groups_vec: Vec<ProxyGroupRow> = match staged_groups {
            Some(g) => g.to_vec(),
            None => db.list_enabled_proxy_groups().unwrap_or_default(),
        };
        let group_ports_map: HashMap<String, u16> = match staged_group_ports {
            Some(m) => m.clone(),
            None => db.get_all_group_ports().unwrap_or_default(),
        };
        let region_hints = db.get_node_region_hints().unwrap_or_default();

        let mut isolated_bad_ids = Vec::new();
        let mut isolation_reason = None;
        let mut skipped_group_names = Vec::new();
        let mut group_member_counts = HashMap::new();

        let built = self.prepare_and_validate_with_isolation(
            db,
            runnable,
            &groups_vec,
            &group_ports_map,
            &region_hints,
            settings,
            mihomo_secret,
            pu,
            pp,
            allow_isolate_bad_nodes,
            strict_groups,
            &mut isolated_bad_ids,
            &mut isolation_reason,
            &mut skipped_group_names,
            &mut group_member_counts,
        )?;

        if !skipped_group_names.is_empty() {
            let msg = format!(
                "自动发布时跳过了配置异常的分组: {}",
                skipped_group_names.join(", ")
            );
            tracing::warn!("{}", msg);
            db.record_audit("system", "group.skip_invalid", "proxy_group", None, "warning", &msg);
        }

        // Check external OS port conflicts for any newly added ports
        let owned = self.active_ports_snapshot();
        let conflicts = PortAllocator::check_external_conflicts(
            &settings.listen_ip,
            &built.listener_ports,
            &owned,
        );
        if !conflicts.is_empty() {
            let rev = db.create_config_revision(
                &built.config_hash,
                &self.cfg.candidate_config_path().to_string_lossy(),
                built.node_count as i64,
                built.listener_count as i64,
                "failed",
            )?;
            let reason = format!("发现外部端口冲突: {:?}", conflicts);
            let _ = db.update_config_revision_status(&rev.id, "failed", false, None, Some(&reason));
            return Err(AppError::conflict("PORT_CONFLICT_DETECTED", reason));
        }

        // Write validated candidate file
        let candidate_path = self.cfg.candidate_config_path();
        write_file_atomic_0600(&candidate_path, &built.yaml_content)
            .map_err(|e| AppError::internal(format!("写入 candidate.yaml 失败: {}", e)))?;

        // Record validated revision
        let rev = db.create_config_revision(
            &built.config_hash,
            &candidate_path.to_string_lossy(),
            built.node_count as i64,
            built.listener_count as i64,
            "validated",
        )?;

        // Save immutable revision backup file right away so we can roll back to any applied revision
        let rev_backup_path = self.cfg.mihomo_backups_dir.join(format!(
            "rev_{}_{}.yaml",
            rev.revision,
            Utc::now().format("%Y%m%dT%H%M%SZ")
        ));
        write_file_atomic_0600(&rev_backup_path, &built.yaml_content)
            .map_err(|e| AppError::internal(format!("写入配置快照失败: {}", e)))?;

        // Backup existing current.yaml for immediate rollback if apply fails
        let current_path = self.cfg.current_config_path();
        let prev_content = if current_path.exists() {
            std::fs::read_to_string(&current_path).ok()
        } else {
            None
        };

        // Apply phase: write current.yaml atomically and hot-reload or spawn Mihomo
        if let Err(e) = write_file_atomic_0600(&current_path, &built.yaml_content) {
            let reason = format!("写入 current.yaml 失败: {}", e);
            let _ = db.update_config_revision_status(&rev.id, "failed", false, None, Some(&reason));
            return Err(AppError::internal(reason));
        }

        let apply_res = self
            .reload_or_start(&current_path, &settings.listen_ip, &built.listener_ports)
            .await;
        match apply_res {
            Ok(()) => {
                *self.active_ports.lock().unwrap() = built.listener_ports.into_iter().collect();
                let _ = db.update_config_revision_status(
                    &rev.id,
                    "applied",
                    true,
                    Some(&rev_backup_path.to_string_lossy()),
                    None,
                );
                self.prune_old_backups(settings.backup_keep_count as usize);
                if staged_groups.is_none() && !group_member_counts.is_empty() {
                    let _ = db.update_group_member_counts(&group_member_counts);
                }
                let updated = db
                    .get_config_revision(&rev.id)?
                    .unwrap_or(rev);
                let outcome = PublishOutcome {
                    revision: updated,
                    isolated_incompatible_node_ids: isolated_bad_ids,
                    isolation_reason,
                    skipped_group_names,
                    group_member_counts,
                };
                on_applied(&outcome)?;
                Ok(outcome)
            }
            Err(apply_err) => {
                let err_msg = redact_error_message(&apply_err.to_string());
                tracing::error!(error = %err_msg, "Apply failed, initiating rollback");
                let _ = db.update_config_revision_status(
                    &rev.id,
                    "failed",
                    false,
                    Some(&rev_backup_path.to_string_lossy()),
                    Some(&err_msg),
                );

                // Rollback to previous current.yaml
                if let Some(prev) = prev_content {
                    if let Err(rb_err) = self.rollback_content(&current_path, &prev).await {
                        tracing::error!(error = %rb_err, "CRITICAL: Rollback failed! Entering degraded state");
                        let _ = db.set_setting("system_state", "degraded");
                        return Err(AppError::internal(format!(
                            "配置应用失败且回滚失败，系统已进入 degraded 状态: {}",
                            redact_error_message(&rb_err.to_string())
                        )));
                    }
                }
                Err(AppError::bad_gateway(
                    "MIHOMO_APPLY_FAILED_ROLLED_BACK",
                    format!("Mihomo 配置应用失败，已自动回滚至上一版有效配置: {}", err_msg),
                    serde_json::json!({}),
                ))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_groups_or_skip(
        &self,
        runnable: &[(NodeRow, u16)],
        group_specs: &[GroupBuildSpec],
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        strict_groups: bool,
        initial_err: &str,
        skipped_group_names: &mut Vec<String>,
    ) -> AppResult<BuiltMihomoConfig> {
        let mut valid_specs = Vec::new();
        let mut invalid_names = Vec::new();
        let probe_path = self.cfg.mihomo_dir.join("probe_group_validate.yaml");

        for spec in group_specs {
            let single_res = build_mihomo_config_with_groups(
                runnable,
                std::slice::from_ref(spec),
                settings,
                self.cfg.mihomo_controller_port,
                mihomo_secret,
                pu,
                pp,
            );
            let ok = match single_res {
                Ok(built_single) => {
                    if write_file_atomic_0600(&probe_path, &built_single.yaml_content).is_ok() {
                        let v = self.validate_config_file(&probe_path).is_ok();
                        let _ = std::fs::remove_file(&probe_path);
                        v
                    } else {
                        false
                    }
                }
                Err(_) => false,
            };
            if ok {
                valid_specs.push(spec.clone());
            } else {
                invalid_names.push(spec.display_name.clone());
            }
        }

        if strict_groups {
            return Err(AppError::unprocessable(
                "GROUP_CONFIG_INVALID",
                format!("分组配置未通过 Mihomo 校验: {}", initial_err),
                serde_json::json!({
                    "invalid_groups": invalid_names,
                }),
            ));
        }

        // Non-strict (auto-sync / node updates): skip invalid groups and publish valid ones
        if invalid_names.is_empty() {
            // Combined groups failed even though each individual group passed (e.g. duplicate port/name) -> drop all groups
            skipped_group_names.extend(group_specs.iter().map(|s| s.display_name.clone()));
            valid_specs.clear();
        } else {
            skipped_group_names.extend(invalid_names);
        }

        let candidate_path = self.cfg.candidate_config_path();
        let rebuilt = build_mihomo_config_with_groups(
            runnable,
            &valid_specs,
            settings,
            self.cfg.mihomo_controller_port,
            mihomo_secret,
            pu,
            pp,
        )
        .map_err(|e| AppError::unprocessable("CONFIG_BUILD_FAILED", e.to_string(), serde_json::json!({})))?;
        write_file_atomic_0600(&candidate_path, &rebuilt.yaml_content)
            .map_err(|e| AppError::internal(e.to_string()))?;
        if let Err(err2) = self.validate_config_file(&candidate_path) {
            // Final fallback in non-strict mode: publish nodes only
            skipped_group_names.extend(valid_specs.iter().map(|s| s.display_name.clone()));
            let nodes_only = build_mihomo_config(
                runnable,
                settings,
                self.cfg.mihomo_controller_port,
                mihomo_secret,
                pu,
                pp,
            )
            .map_err(|e| AppError::unprocessable("CONFIG_BUILD_FAILED", e.to_string(), serde_json::json!({})))?;
            write_file_atomic_0600(&candidate_path, &nodes_only.yaml_content)
                .map_err(|e| AppError::internal(e.to_string()))?;
            self.validate_config_file(&candidate_path).map_err(|_| {
                AppError::unprocessable(
                    "MIHOMO_VALIDATION_FAILED",
                    format!("跳过异常分组后仍校验失败: {}", err2),
                    serde_json::json!({}),
                )
            })?;
            return Ok(nodes_only);
        }
        Ok(rebuilt)
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_and_validate_with_isolation(
        &self,
        db: &Database,
        runnable: &mut Vec<(NodeRow, u16)>,
        groups: &[ProxyGroupRow],
        group_ports: &HashMap<String, u16>,
        region_hints: &crate::db::repo::NodeRegionHints,
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        allow_isolate: bool,
        strict_groups: bool,
        isolated_ids: &mut Vec<String>,
        isolation_reason: &mut Option<String>,
        skipped_group_names: &mut Vec<String>,
        group_member_counts: &mut HashMap<String, i64>,
    ) -> AppResult<BuiltMihomoConfig> {
        let candidate_path = self.cfg.candidate_config_path();
        let (group_specs, counts) =
            build_group_specs(groups, runnable, region_hints, group_ports, settings);
        *group_member_counts = counts;

        let built_res = build_mihomo_config_with_groups(
            runnable,
            &group_specs,
            settings,
            self.cfg.mihomo_controller_port,
            mihomo_secret,
            pu,
            pp,
        );

        let built = match built_res {
            Ok(b) => b,
            Err(build_err) => {
                if !group_specs.is_empty() {
                    // Check whether nodes-only builds cleanly -> then it's a group build error (e.g. port collision)
                    if build_mihomo_config(
                        runnable,
                        settings,
                        self.cfg.mihomo_controller_port,
                        mihomo_secret,
                        pu,
                        pp,
                    )
                    .is_ok()
                    {
                        return self.validate_groups_or_skip(
                            runnable,
                            &group_specs,
                            settings,
                            mihomo_secret,
                            pu,
                            pp,
                            strict_groups,
                            &build_err.to_string(),
                            skipped_group_names,
                        );
                    }
                }
                return Err(AppError::unprocessable(
                    "CONFIG_BUILD_FAILED",
                    build_err.to_string(),
                    serde_json::json!({}),
                ));
            }
        };

        write_file_atomic_0600(&candidate_path, &built.yaml_content)
            .map_err(|e| AppError::internal(e.to_string()))?;

        match self.validate_config_file(&candidate_path) {
            Ok(()) => Ok(built),
            Err(initial_err) => {
                // Step 1: Separate group errors from node errors BEFORE any node bisection!
                if !group_specs.is_empty() {
                    let probe_nodes_path = self.cfg.mihomo_dir.join("probe_nodes_only.yaml");
                    if let Ok(nodes_only) = build_mihomo_config(
                        runnable,
                        settings,
                        self.cfg.mihomo_controller_port,
                        mihomo_secret,
                        pu,
                        pp,
                    ) {
                        if write_file_atomic_0600(&probe_nodes_path, &nodes_only.yaml_content).is_ok() {
                            let nodes_valid = self.validate_config_file(&probe_nodes_path).is_ok();
                            let _ = std::fs::remove_file(&probe_nodes_path);
                            if nodes_valid {
                                tracing::warn!(
                                    error = %initial_err,
                                    strict_groups = strict_groups,
                                    "Nodes-only config passed mihomo -t; isolating error to proxy-groups without touching nodes"
                                );
                                return self.validate_groups_or_skip(
                                    runnable,
                                    &group_specs,
                                    settings,
                                    mihomo_secret,
                                    pu,
                                    pp,
                                    strict_groups,
                                    &initial_err,
                                    skipped_group_names,
                                );
                            }
                        }
                    }
                }

                // Step 2: Nodes themselves failed validation
                if !allow_isolate || runnable.is_empty() {
                    let rev = db.create_config_revision(
                        &built.config_hash,
                        &candidate_path.to_string_lossy(),
                        built.node_count as i64,
                        built.listener_count as i64,
                        "failed",
                    )?;
                    let _ = db.update_config_revision_status(
                        &rev.id,
                        "failed",
                        false,
                        None,
                        Some(&initial_err),
                    );
                    return Err(AppError::unprocessable(
                        "MIHOMO_VALIDATION_FAILED",
                        format!("Mihomo 配置校验失败，未替换当前运行配置: {}", initial_err),
                        serde_json::json!({ "revision_id": rev.id }),
                    ));
                }

                tracing::warn!(error = %initial_err, "Nodes config failed mihomo -t; isolating incompatible nodes via binary search");
                let bad_indices = self.find_invalid_node_indices(
                    runnable,
                    settings,
                    mihomo_secret,
                    pu,
                    pp,
                );
                if bad_indices.is_empty() {
                    return Err(AppError::unprocessable(
                        "MIHOMO_VALIDATION_FAILED",
                        format!("Mihomo 配置校验失败: {}", initial_err),
                        serde_json::json!({}),
                    ));
                }
                let bad_set: HashSet<usize> = bad_indices.into_iter().collect();
                *isolation_reason = Some(format!("Mihomo 配置校验不兼容: {}", initial_err));
                for &idx in &bad_set {
                    let node = &runnable[idx].0;
                    isolated_ids.push(node.id.clone());
                }
                let mut filtered = Vec::with_capacity(runnable.len() - bad_set.len());
                for (i, item) in runnable.drain(..).enumerate() {
                    if !bad_set.contains(&i) {
                        filtered.push(item);
                    }
                }
                *runnable = filtered;

                // Re-resolve group members against the filtered runnable nodes
                let (re_specs, re_counts) =
                    build_group_specs(groups, runnable, region_hints, group_ports, settings);
                *group_member_counts = re_counts;

                let rebuilt = build_mihomo_config_with_groups(
                    runnable,
                    &re_specs,
                    settings,
                    self.cfg.mihomo_controller_port,
                    mihomo_secret,
                    pu,
                    pp,
                )
                .map_err(|e| AppError::unprocessable("CONFIG_BUILD_FAILED", e.to_string(), serde_json::json!({})))?;
                write_file_atomic_0600(&candidate_path, &rebuilt.yaml_content)
                    .map_err(|e| AppError::internal(e.to_string()))?;
                if let Err(err2) = self.validate_config_file(&candidate_path) {
                    if !re_specs.is_empty() {
                        return self.validate_groups_or_skip(
                            runnable,
                            &re_specs,
                            settings,
                            mihomo_secret,
                            pu,
                            pp,
                            strict_groups,
                            &err2,
                            skipped_group_names,
                        );
                    }
                    return Err(AppError::unprocessable(
                        "MIHOMO_VALIDATION_FAILED",
                        format!("隔离不兼容节点后仍校验失败: {}", err2),
                        serde_json::json!({}),
                    ));
                }
                Ok(rebuilt)
            }
        }
    }

    fn find_invalid_node_indices(
        &self,
        nodes: &[(NodeRow, u16)],
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
    ) -> Vec<usize> {
        let mut bad = Vec::new();
        let indices: Vec<usize> = (0..nodes.len()).collect();
        self.bisect_invalid(&indices, nodes, settings, mihomo_secret, pu, pp, &mut bad);
        bad
    }

    #[allow(clippy::too_many_arguments)]
    fn bisect_invalid(
        &self,
        indices: &[usize],
        all_nodes: &[(NodeRow, u16)],
        settings: &SystemSettings,
        mihomo_secret: &str,
        pu: &str,
        pp: &str,
        bad: &mut Vec<usize>,
    ) {
        if indices.is_empty() {
            return;
        }
        let subset: Vec<(NodeRow, u16)> = indices.iter().map(|&i| all_nodes[i].clone()).collect();
        let Ok(built) = build_mihomo_config(
            &subset,
            settings,
            self.cfg.mihomo_controller_port,
            mihomo_secret,
            pu,
            pp,
        ) else {
            if indices.len() == 1 {
                bad.push(indices[0]);
            } else {
                let mid = indices.len() / 2;
                self.bisect_invalid(&indices[..mid], all_nodes, settings, mihomo_secret, pu, pp, bad);
                self.bisect_invalid(&indices[mid..], all_nodes, settings, mihomo_secret, pu, pp, bad);
            }
            return;
        };

        let probe_path = self.cfg.mihomo_dir.join("probe_validate.yaml");
        if write_file_atomic_0600(&probe_path, &built.yaml_content).is_err() {
            return;
        }
        let valid = self.validate_config_file(&probe_path).is_ok();
        let _ = std::fs::remove_file(&probe_path);

        if valid {
            return;
        }
        if indices.len() == 1 {
            bad.push(indices[0]);
            return;
        }
        let mid = indices.len() / 2;
        self.bisect_invalid(&indices[..mid], all_nodes, settings, mihomo_secret, pu, pp, bad);
        self.bisect_invalid(&indices[mid..], all_nodes, settings, mihomo_secret, pu, pp, bad);
    }

    async fn reload_or_start(
        &self,
        current_path: &Path,
        listen_ip: &str,
        expected_ports: &[u16],
    ) -> anyhow::Result<()> {
        let abs_path = current_path
            .canonicalize()
            .unwrap_or_else(|_| current_path.to_path_buf());

        if self.client.version().await.is_ok() {
            self.client.reload_config(&abs_path).await?;
        } else {
            self.stop_process();
            self.spawn_process(&abs_path)?;
            let mut up = false;
            for _ in 0..32 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if self.client.version().await.is_ok() {
                    up = true;
                    break;
                }
            }
            if !up {
                anyhow::bail!("Mihomo 启动后 Controller 未就绪");
            }
        }

        // Verify controller responds and sample listeners are accepting TCP connections on the actual listen host
        tokio::time::sleep(Duration::from_millis(350)).await;
        self.client.version().await?;

        let probe_host = if listen_ip.is_empty() || listen_ip == "0.0.0.0" || listen_ip == "::" {
            "127.0.0.1"
        } else {
            listen_ip
        };

        let sample_count = expected_ports.len().min(5);
        for &port in expected_ports.iter().take(sample_count) {
            let mut ok = false;
            for _ in 0..8 {
                if tokio::time::timeout(
                    Duration::from_secs(2),
                    tokio::net::TcpStream::connect((probe_host, port)),
                )
                .await
                .map(|r| r.is_ok())
                .unwrap_or(false)
                {
                    ok = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            if !ok {
                anyhow::bail!(
                    "配置应用后关键 Listener 端口 {}:{} 未监听",
                    probe_host,
                    port
                );
            }
        }
        Ok(())
    }

    async fn rollback_content(&self, current_path: &Path, prev_yaml: &str) -> anyhow::Result<()> {
        write_file_atomic_0600(current_path, prev_yaml)?;
        let (prev_listen, prev_ports) = extract_listen_and_ports_from_yaml(prev_yaml);
        self.reload_or_start(current_path, &prev_listen, &prev_ports)
            .await?;
        *self.active_ports.lock().unwrap() = prev_ports.into_iter().collect();
        Ok(())
    }

    /// Manually rollback to a specific stored config revision backup file.
    pub async fn rollback_to_revision(
        &self,
        db: &Database,
        revision_id: &str,
    ) -> AppResult<ConfigRevisionRow> {
        let _guard = self.publish_lock.lock().await;

        let target = db
            .get_config_revision(revision_id)?
            .ok_or_else(|| AppError::not_found("REVISION_NOT_FOUND", "配置版本不存在"))?;
        if target.status == "failed" || target.status == "candidate" {
            return Err(AppError::bad_request(
                "ROLLBACK_INVALID_STATUS",
                format!("无法回滚到状态为 {} 的未应用配置版本", target.status),
            ));
        }

        let target_path = PathBuf::from(&target.file_path);
        if !target_path.exists() {
            return Err(AppError::not_found(
                "REVISION_FILE_MISSING",
                "该版本的备份文件已不存在，无法回滚",
            ));
        }

        let content = std::fs::read_to_string(&target_path)
            .map_err(|e| AppError::internal(format!("读取历史配置失败: {}", e)))?;
        if sha256_hex(content.as_bytes()) != target.config_hash {
            return Err(AppError::unprocessable(
                "ROLLBACK_HASH_MISMATCH",
                "历史配置备份文件哈希校验不匹配，已拒绝回滚",
                serde_json::json!({}),
            ));
        }

        if let Err(err) = self.validate_config_file(&target_path) {
            return Err(AppError::unprocessable(
                "ROLLBACK_VALIDATION_FAILED",
                format!("目标回滚版本校验失败: {}", err),
                serde_json::json!({}),
            ));
        }

        let (rb_listen, rb_ports) = extract_listen_and_ports_from_yaml(&content);
        let current_path = self.cfg.current_config_path();
        write_file_atomic_0600(&current_path, &content)
            .map_err(|e| AppError::internal(format!("写入回滚配置失败: {}", e)))?;

        if let Err(err) = self
            .reload_or_start(&current_path, &rb_listen, &rb_ports)
            .await
        {
            let _ = db.set_setting("system_state", "degraded");
            return Err(AppError::internal(format!(
                "回滚重载失败，系统已标记为 degraded: {}",
                redact_error_message(&err.to_string())
            )));
        }

        *self.active_ports.lock().unwrap() = rb_ports.into_iter().collect();

        // Record new revision marking rollback
        let new_rev = db.create_config_revision(
            &target.config_hash,
            &target.file_path,
            target.node_count,
            target.listener_count,
            "rolled_back",
        )?;
        let _ = db.update_config_revision_status(
            &new_rev.id,
            "rolled_back",
            true,
            Some(&target.file_path),
            Some(&format!("回滚至版本 #{}", target.revision)),
        );
        let _ = db.set_setting("system_state", "healthy");
        Ok(db.get_config_revision(&new_rev.id)?.unwrap_or(new_rev))
    }

    pub async fn runtime_status(&self) -> MihomoRuntimeStatus {
        let ver = self.client.version().await.ok();
        let pid = self
            .child
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| c.id())
            .or_else(|| {
                std::fs::read_to_string(self.cfg.mihomo_pid_path())
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
            });
        let ports = self.active_ports_snapshot();
        let mut sorted: Vec<u16> = ports.into_iter().collect();
        sorted.sort_unstable();
        let active_listener_count = sorted.len();
        let sample = sorted.into_iter().take(10).collect();

        MihomoRuntimeStatus {
            binary_path: self.cfg.mihomo_binary.to_string_lossy().to_string(),
            binary_exists: self.cfg.mihomo_binary.exists(),
            running: ver.is_some(),
            pid,
            controller_url: format!("http://127.0.0.1:{}", self.cfg.mihomo_controller_port),
            controller_healthy: ver.is_some(),
            version: ver.map(|v| v.version),
            active_listener_count,
            active_ports_sample: sample,
            current_config_exists: self.cfg.current_config_path().exists(),
        }
    }

    fn prune_old_backups(&self, keep: usize) {
        let Ok(entries) = std::fs::read_dir(&self.cfg.mihomo_backups_dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("yaml") {
                    let mtime = e.metadata().ok()?.modified().ok()?;
                    Some((p, mtime))
                } else {
                    None
                }
            })
            .collect();
        files.sort_by(|a, b| b.1.cmp(&a.1));
        for (p, _) in files.into_iter().skip(keep.max(3)) {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Drop for MihomoManager {
    fn drop(&mut self) {
        self.stop_process();
    }
}

fn extract_listen_and_ports_from_yaml(yaml: &str) -> (String, Vec<u16>) {
    let mut listen_ip = "0.0.0.0".to_string();
    let mut ports = Vec::new();
    if let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(yaml) {
        if let Some(listeners) = val.get("listeners").and_then(|v| v.as_sequence()) {
            for l in listeners {
                if let Some(ip) = l.get("listen").and_then(|v| v.as_str()) {
                    listen_ip = ip.to_string();
                }
                if let Some(p) = l.get("port").and_then(|v| v.as_u64()) {
                    ports.push(p as u16);
                }
            }
        }
    }
    (listen_ip, ports)
}

pub fn write_file_atomic_0600(path: &Path, content: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.yaml");
    let tmp_path = parent.join(format!(".{}.{}.tmp", stem, Uuid::new_v4().simple()));
    std::fs::write(&tmp_path, content)?;
    set_file_permissions_0600(&tmp_path);
    std::fs::rename(&tmp_path, path)?;
    set_file_permissions_0600(path);
    Ok(())
}

pub type SharedMihomoManager = Arc<MihomoManager>;

/// BR-009 safety check: returns true only when both the process executable (`comm`) and
/// full untruncated `args` belong to our managed standalone `mihomo` binary running against
/// `mihomo_dir`, explicitly excluding Clash Verge Rev (`verge-mihomo` / `clash-verge`) and
/// unrelated wrapper processes (e.g., `python3 ... /tmp/mihomo -d ...`).
pub(crate) fn is_managed_mihomo_process(comm: &str, args: &str, mihomo_dir: &Path) -> bool {
    let comm_trimmed = comm.trim();
    let trimmed = args.trim();
    if comm_trimmed.is_empty() || trimmed.is_empty() {
        return false;
    }

    let comm_lower = comm_trimmed.to_ascii_lowercase();
    let lower = trimmed.to_ascii_lowercase();
    if comm_lower.contains("verge-mihomo")
        || comm_lower.contains("clash-verge")
        || lower.contains("verge-mihomo")
        || lower.contains("clash-verge")
    {
        return false;
    }

    // Executable basename must strictly be `mihomo` (or `mihomo.exe` on Windows)
    let comm_name = Path::new(comm_trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    if !matches!(comm_name.as_deref(), Some("mihomo" | "mihomo.exe")) {
        return false;
    }

    // Also verify the executable portion before `-d` is strictly `comm` (or basename `mihomo`
    // without extra leading interpreter tokens)
    let Some((bin_part, _)) = trimmed.split_once(" -d ") else {
        return false;
    };
    let bin_trimmed = bin_part.trim();
    let bin_basename = Path::new(bin_trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    let bin_matches_comm = bin_trimmed == comm_trimmed
        || matches!(bin_basename.as_deref(), Some("mihomo" | "mihomo.exe"))
            && !bin_trimmed.chars().any(char::is_whitespace);
    if !bin_matches_comm {
        return false;
    }

    let mut candidate_dirs = vec![mihomo_dir.to_path_buf()];
    if let Ok(canon) = mihomo_dir.canonicalize() {
        if canon != mihomo_dir {
            candidate_dirs.push(canon);
        }
    }

    candidate_dirs.iter().any(|dir| {
        let dir_raw = dir.to_string_lossy();
        let dir_str = dir_raw.trim_end_matches('/');
        if dir_str.is_empty() {
            return false;
        }
        let needle = format!(" -d {}", dir_str);
        if let Some(pos) = trimmed.find(&needle) {
            let after = &trimmed[pos + needle.len()..];
            after.is_empty()
                || after.starts_with(char::is_whitespace)
                || after == "/"
                || (after.starts_with('/') && after[1..].starts_with(char::is_whitespace))
        } else {
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_managed_mihomo_process_guards_clash_verge_rev() {
        let managed_dir = Path::new("/tmp/porvel/runtime/mihomo");

        // Exact managed process should match (with or without trailing slash on -d dir)
        assert!(is_managed_mihomo_process(
            "/opt/homebrew/bin/mihomo",
            "/opt/homebrew/bin/mihomo -d /tmp/porvel/runtime/mihomo -f /tmp/porvel/runtime/mihomo/current.yaml",
            managed_dir
        ));
        assert!(is_managed_mihomo_process(
            "/opt/homebrew/bin/mihomo",
            "/opt/homebrew/bin/mihomo -d /tmp/porvel/runtime/mihomo/ -f /tmp/porvel/runtime/mihomo/current.yaml",
            managed_dir
        ));
        assert!(is_managed_mihomo_process(
            "mihomo",
            "mihomo -d /tmp/porvel/runtime/mihomo",
            managed_dir
        ));

        // Clash Verge Rev verge-mihomo must NEVER match
        assert!(!is_managed_mihomo_process(
            "/Applications/Clash Verge.app/Contents/MacOS/verge-mihomo",
            "/Applications/Clash Verge.app/Contents/MacOS/verge-mihomo -d /tmp/clash-verge-rev/io.github.clash-verge-rev.clash-verge-rev -f /tmp/clash-verge-rev/io.github.clash-verge-rev.clash-verge-rev/clash-verge.yaml",
            managed_dir
        ));
        // Even if verge-mihomo somehow referenced our managed dir, still must NOT match
        assert!(!is_managed_mihomo_process(
            "/Applications/Clash Verge.app/Contents/MacOS/verge-mihomo",
            "/Applications/Clash Verge.app/Contents/MacOS/verge-mihomo -d /tmp/porvel/runtime/mihomo -f /tmp/porvel/runtime/mihomo/current.yaml",
            managed_dir
        ));

        // Unrelated interpreter/wrapper mentioning `/tmp/mihomo -d <managed_dir>` must NEVER match
        assert!(!is_managed_mihomo_process(
            "/usr/bin/python3",
            "/usr/bin/python3 -c 'import time; time.sleep(30)' /tmp/mihomo -d /tmp/porvel/runtime/mihomo",
            managed_dir
        ));

        // Another mihomo instance with a different or prefix-colliding dir must NOT match
        assert!(!is_managed_mihomo_process(
            "/opt/homebrew/bin/mihomo",
            "/opt/homebrew/bin/mihomo -d /tmp/other/mihomo -f /tmp/other/mihomo/config.yaml",
            managed_dir
        ));
        assert!(!is_managed_mihomo_process(
            "/opt/homebrew/bin/mihomo",
            "/opt/homebrew/bin/mihomo -d /tmp/porvel/runtime/mihomo2 -f /tmp/c.yaml",
            managed_dir
        ));

        // Unrelated or empty args must NOT match
        assert!(!is_managed_mihomo_process("", "", managed_dir));
        assert!(!is_managed_mihomo_process(
            "/usr/bin/python3",
            "/usr/bin/python3 server.py",
            managed_dir
        ));
    }
}
