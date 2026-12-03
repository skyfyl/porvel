use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionRow {
    pub id: String,
    pub short_code: String,
    pub name: String,
    pub source_type: String,
    pub sub_store_ref: String,
    pub output_format: String,
    pub static_default_protocol: String,
    pub enabled: bool,
    pub sync_interval_minutes: i64,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_message: Option<String>,
    pub last_node_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

/// Public API representation with sub_store_ref redacted (URLs redacted, static lists summarized).
#[derive(Debug, Clone, Serialize)]
pub struct SubscriptionDto {
    pub id: String,
    pub short_code: String,
    pub name: String,
    pub source_type: String,
    pub sub_store_ref_redacted: String,
    pub output_format: String,
    pub static_default_protocol: String,
    pub static_line_count: usize,
    pub enabled: bool,
    pub sync_interval_minutes: i64,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_message: Option<String>,
    pub last_node_count: i64,
    pub active_node_count: i64,
    pub allocated_port_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRow {
    pub id: String,
    pub subscription_id: String,
    pub source_node_id: Option<String>,
    pub logical_key: String,
    pub config_fingerprint: String,
    pub display_name: String,
    pub mihomo_name: String,
    pub protocol: String,
    pub server: String,
    pub server_port: i64,
    /// Full normalized Mihomo proxy config JSON (contains secrets - NEVER return raw to frontend!)
    pub normalized_config: String,
    pub incompatible_reason: Option<String>,
    pub status: String, // ACTIVE, MISSING, DELETED, INCOMPATIBLE, IDENTITY_AMBIGUOUS
    pub enabled: bool,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub missing_since: Option<String>,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeDto {
    pub id: String,
    pub subscription_id: String,
    pub subscription_name: String,
    pub subscription_short_code: String,
    pub source_node_id: Option<String>,
    pub logical_key: String,
    pub config_fingerprint: String,
    pub display_name: String,
    pub mihomo_name: String,
    pub protocol: String,
    pub server: String,
    pub server_port: i64,
    pub config_summary: Value,
    pub incompatible_reason: Option<String>,
    pub status: String,
    pub enabled: bool,
    pub local_port: Option<u16>,
    pub port_status: Option<String>,
    pub region_code: Option<String>,
    pub region_name: Option<String>,
    pub region_source: Option<String>, // "geoip" | "name"
    pub latest_listener_status: Option<String>,
    pub latest_proxy_status: Option<String>,
    pub latest_latency_ms: Option<i64>,
    pub latest_egress_ip: Option<String>,
    pub egress_checked_at: Option<String>,
    pub udp_configured: bool,
    pub udp_ok: Option<bool>,
    pub udp_checked_at: Option<String>,
    pub latest_checked_at: Option<String>,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub missing_since: Option<String>,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeHistoryRow {
    pub id: String,
    pub node_id: String,
    pub sync_run_id: Option<String>,
    pub event_type: String,
    pub old_status: Option<String>,
    pub new_status: Option<String>,
    pub old_display_name: Option<String>,
    pub new_display_name: Option<String>,
    pub old_fingerprint: Option<String>,
    pub new_fingerprint: Option<String>,
    pub details_redacted: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortAllocationRow {
    pub port: u16,
    pub node_id: Option<String>,
    pub group_id: Option<String>,
    pub status: String, // allocated, reserved, free, conflict
    pub allocated_at: Option<String>,
    pub reserved_until: Option<String>,
    pub released_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PortDto {
    pub port: u16,
    pub status: String,
    pub port_kind: String, // "node" | "group" | "unassigned"
    pub listen_ip: String,
    pub lan_ip: String,
    pub local_http_proxy: String,
    pub local_socks5_proxy: String,
    pub lan_http_proxy: String,
    pub lan_socks5_proxy: String,
    pub auth_enabled: bool,
    pub node_id: Option<String>,
    pub node_display_name: Option<String>,
    pub node_mihomo_name: Option<String>,
    pub node_protocol: Option<String>,
    pub node_status: Option<String>,
    pub node_enabled: Option<bool>,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub group_type: Option<String>,
    pub subscription_id: Option<String>,
    pub subscription_name: Option<String>,
    pub region_code: Option<String>,
    pub region_name: Option<String>,
    pub region_source: Option<String>,
    pub latest_listener_status: Option<String>,
    pub latest_proxy_status: Option<String>,
    pub latest_latency_ms: Option<i64>,
    pub latest_egress_ip: Option<String>,
    pub udp_configured: Option<bool>,
    pub udp_ok: Option<bool>,
    pub udp_checked_at: Option<String>,
    pub allocated_at: Option<String>,
    pub reserved_until: Option<String>,
    pub released_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncRunRow {
    pub id: String,
    pub subscription_id: Option<String>,
    pub subscription_name: Option<String>,
    pub trigger_type: String,
    pub mode: String, // dry_run | apply
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String, // running | succeeded | failed | partial
    pub source_node_count: i64,
    pub added_count: i64,
    pub modified_count: i64,
    pub renamed_count: i64,
    pub missing_count: i64,
    pub recovered_count: i64,
    pub deleted_count: i64,
    pub incompatible_count: i64,
    pub ambiguous_count: i64,
    pub error_code: Option<String>,
    pub error_message_redacted: Option<String>,
    pub diff_summary_json: Option<String>,
    pub config_revision_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeHealthCheckRow {
    pub id: String,
    pub node_id: String,
    pub checked_at: String,
    pub listener_status: String, // listener_up | listener_down
    pub proxy_status: String,    // proxy_connectivity_ok | proxy_failed | skipped
    pub http_ok: bool,
    pub socks5_ok: bool,
    pub udp_ok: Option<bool>,
    pub latency_ms: Option<i64>,
    pub test_target: String,
    pub egress_ip: Option<String>,
    pub egress_country_code: Option<String>,
    pub egress_region: Option<String>,
    pub error_code: Option<String>,
    pub error_message_redacted: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionOptionDto {
    pub code: String,
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigRevisionRow {
    pub id: String,
    pub revision: i64,
    pub config_hash: String,
    pub file_path: String,
    pub node_count: i64,
    pub listener_count: i64,
    pub created_at: String,
    pub applied_at: Option<String>,
    pub status: String, // candidate | validated | applied | rolled_back | failed
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogRow {
    pub id: String,
    pub actor: String,
    pub request_id: String,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub result: String,
    pub summary_redacted: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSettings {
    pub port_pool_start: u16,
    pub port_pool_end: u16,
    pub group_port_pool_start: u16,
    pub group_port_pool_end: u16,
    pub delete_grace_hours: i64,
    pub default_sync_interval_minutes: i64,
    pub listen_ip: String,
    pub lan_ip: String,
    pub proxy_auth_enabled: bool,
    pub bypass_private_network: bool,
    pub external_api_enabled: bool,
    pub external_api_ip_whitelist: String,
    pub external_api_cooldown_base_secs: i64,
    pub external_api_cooldown_max_secs: i64,
    pub external_api_failure_threshold: i64,
    pub external_api_expose_proxy_credentials: bool,
    pub health_check_interval_minutes: i64,
    pub health_check_target: String,
    pub drop_protection_threshold_pct: i64,
    pub sub_store_base_url: String,
    pub log_retention_days: i64,
    pub backup_keep_count: i64,
    pub system_state: String, // healthy | degraded
    pub connection_log_enabled: bool,
    pub connection_log_retention_days: i64,
    pub connection_log_max_rows: i64,
    pub connection_log_sample_interval_ms: i64,
    pub connection_log_ignore_internal: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaginatedResponse<T: Serialize> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

// --- Request DTOs ---

#[derive(Debug, Deserialize)]
pub struct CreateSubscriptionReq {
    pub name: String,
    pub sub_store_ref: String,
    #[serde(default)]
    pub source_type: Option<String>, // direct_yaml | sub_store | static_list (auto-detected if omitted)
    #[serde(default = "default_output_format")]
    pub output_format: String,
    #[serde(default = "default_static_protocol")]
    pub static_default_protocol: String, // http | socks5
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_sync_interval")]
    pub sync_interval_minutes: i64,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSubscriptionReq {
    pub name: Option<String>,
    pub sub_store_ref: Option<String>,
    pub source_type: Option<String>,
    pub output_format: Option<String>,
    pub static_default_protocol: Option<String>,
    pub enabled: Option<bool>,
    pub sync_interval_minutes: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct SyncRequest {
    #[serde(default = "default_dry_run")]
    pub mode: String, // "dry_run" | "apply"
    #[serde(default)]
    pub force_apply: bool,
}

#[derive(Debug, Deserialize)]
pub struct PatchNodeReq {
    pub enabled: Option<bool>,
    pub display_name: Option<String>,
    /// Optional resolution for IDENTITY_AMBIGUOUS nodes: "ACTIVE" | "DELETED"
    pub resolve_status: Option<String>,
    #[serde(default)]
    pub apply_now: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BatchNodesReq {
    pub node_ids: Vec<String>,
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub apply_now: bool,
}

#[derive(Debug, Deserialize)]
pub struct ReassignPortReq {
    pub new_port: u16,
    pub confirm: bool,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSettingsReq {
    pub port_pool_start: Option<u16>,
    pub port_pool_end: Option<u16>,
    pub group_port_pool_start: Option<u16>,
    pub group_port_pool_end: Option<u16>,
    pub delete_grace_hours: Option<i64>,
    pub default_sync_interval_minutes: Option<i64>,
    pub listen_ip: Option<String>,
    pub lan_ip: Option<String>,
    pub proxy_auth_enabled: Option<bool>,
    pub bypass_private_network: Option<bool>,
    pub external_api_enabled: Option<bool>,
    pub external_api_ip_whitelist: Option<String>,
    pub external_api_cooldown_base_secs: Option<i64>,
    pub external_api_cooldown_max_secs: Option<i64>,
    pub external_api_failure_threshold: Option<i64>,
    pub external_api_expose_proxy_credentials: Option<bool>,
    pub health_check_interval_minutes: Option<i64>,
    pub health_check_target: Option<String>,
    pub drop_protection_threshold_pct: Option<i64>,
    pub sub_store_base_url: Option<String>,
    pub log_retention_days: Option<i64>,
    pub backup_keep_count: Option<i64>,
    pub system_state: Option<String>,
    pub connection_log_enabled: Option<bool>,
    pub connection_log_retention_days: Option<i64>,
    pub connection_log_max_rows: Option<i64>,
    pub connection_log_sample_interval_ms: Option<i64>,
    pub connection_log_ignore_internal: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct HealthCheckReq {
    #[serde(default = "default_true")]
    pub check_egress: bool,
}

#[derive(Debug, Deserialize)]
pub struct BatchHealthCheckReq {
    pub node_ids: Option<Vec<String>>,
    pub subscription_id: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default = "default_true")]
    pub check_egress: bool,
}

#[derive(Debug, Deserialize, Default)]
pub struct BatchUdpCheckReq {
    pub node_ids: Option<Vec<String>>,
    pub subscription_id: Option<String>,
    #[serde(default)]
    pub only_untested: bool,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct RunnableProxyRow {
    pub port: u16,
    pub node_id: String,
    pub node_display_name: String,
    pub node_mihomo_name: String,
    pub protocol: String,
    pub subscription_id: String,
    pub subscription_short_code: String,
    pub subscription_name: String,
    pub latest_listener_status: Option<String>,
    pub latest_proxy_status: Option<String>,
    pub latest_latency_ms: Option<i64>,
    pub latest_egress_ip: Option<String>,
    pub egress_country_code: Option<String>,
    pub egress_region: Option<String>,
    pub udp_configured: bool,
    pub udp_ok: Option<bool>,
    pub udp_checked_at: Option<String>,
    pub latest_checked_at: Option<String>,
}

fn default_output_format() -> String {
    "mihomo".to_string()
}

fn default_static_protocol() -> String {
    "http".to_string()
}

fn default_true() -> bool {
    true
}

fn default_sync_interval() -> i64 {
    360
}

fn default_dry_run() -> String {
    "dry_run".to_string()
}

// --- Proxy Group Models ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupFilter {
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub subscription_ids: Vec<String>,
    #[serde(default)]
    pub protocols: Vec<String>,
    #[serde(default)]
    pub include_keywords: Vec<String>,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    #[serde(default)]
    pub name_regex: Option<String>,
    #[serde(default = "default_true")]
    pub exclude_notice: bool,
    #[serde(default)]
    pub match_all: bool,
    #[serde(default)]
    pub udp_only: bool,
}

impl Default for GroupFilter {
    fn default() -> Self {
        Self {
            regions: Vec::new(),
            subscription_ids: Vec::new(),
            protocols: Vec::new(),
            include_keywords: Vec::new(),
            exclude_keywords: Vec::new(),
            name_regex: None,
            exclude_notice: true,
            match_all: false,
            udp_only: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyGroupRow {
    pub id: String,
    pub name: String,
    pub mihomo_name: String,
    pub group_type: String, // url-test | fallback | load-balance
    pub enabled: bool,
    pub description: Option<String>,
    pub filter_json: String,
    pub include_node_ids: String,  // JSON Vec<String>
    pub exclude_node_ids: String,  // JSON Vec<String>
    pub priority_node_ids: String, // JSON Vec<String>
    pub test_url: Option<String>,
    pub expected_status: Option<String>,
    pub interval_secs: i64,
    pub timeout_ms: i64,
    pub tolerance_ms: i64,
    pub lazy: bool,
    pub max_failed_times: i64,
    pub lb_strategy: Option<String>, // consistent-hashing | round-robin | sticky-sessions
    pub last_member_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

impl ProxyGroupRow {
    pub fn parsed_filter(&self) -> GroupFilter {
        serde_json::from_str(&self.filter_json).unwrap_or_default()
    }

    pub fn parsed_include_node_ids(&self) -> Vec<String> {
        serde_json::from_str(&self.include_node_ids).unwrap_or_default()
    }

    pub fn parsed_exclude_node_ids(&self) -> Vec<String> {
        serde_json::from_str(&self.exclude_node_ids).unwrap_or_default()
    }

    pub fn parsed_priority_node_ids(&self) -> Vec<String> {
        serde_json::from_str(&self.priority_node_ids).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProxyGroupDto {
    pub id: String,
    pub name: String,
    pub mihomo_name: String,
    pub group_type: String,
    pub enabled: bool,
    pub description: Option<String>,
    pub filter: GroupFilter,
    pub include_node_ids: Vec<String>,
    pub exclude_node_ids: Vec<String>,
    pub priority_node_ids: Vec<String>,
    pub test_url: String,
    pub expected_status: Option<String>,
    pub interval_secs: i64,
    pub timeout_ms: i64,
    pub tolerance_ms: i64,
    pub lazy: bool,
    pub max_failed_times: i64,
    pub lb_strategy: Option<String>,
    pub port: Option<u16>,
    pub listen_ip: String,
    pub lan_ip: String,
    pub local_http_proxy: Option<String>,
    pub local_socks5_proxy: Option<String>,
    pub lan_http_proxy: Option<String>,
    pub lan_socks5_proxy: Option<String>,
    pub auth_enabled: bool,
    pub member_count: usize,
    pub is_empty: bool,
    pub mihomo_available: bool,
    pub runtime_now: Option<String>,
    pub runtime_now_display_name: Option<String>,
    pub runtime_now_delay_ms: Option<u64>,
    pub runtime_alive_count: Option<usize>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupMemberDto {
    pub node_id: String,
    pub mihomo_name: String,
    pub display_name: String,
    pub subscription_id: String,
    pub subscription_name: String,
    pub subscription_short_code: String,
    pub protocol: String,
    pub local_port: u16,
    pub region_code: Option<String>,
    pub region_name: Option<String>,
    pub region_source: Option<String>,
    pub latest_latency_ms: Option<i64>,
    pub latest_proxy_status: Option<String>,
    pub udp_configured: bool,
    pub udp_ok: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupDetailDto {
    #[serde(flatten)]
    pub group: ProxyGroupDto,
    pub members: Vec<GroupMemberDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupRuntimeMemberDto {
    pub node_id: Option<String>,
    pub mihomo_name: String,
    pub display_name: String,
    pub subscription_name: Option<String>,
    pub alive: bool,
    pub last_delay_ms: Option<u64>,
    pub last_tested_at: Option<String>,
    pub is_current: bool,
    pub udp_configured: Option<bool>,
    pub udp_ok: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupRuntimeDto {
    pub group_id: String,
    pub mihomo_name: String,
    pub mihomo_available: bool,
    pub now: Option<String>,
    pub now_display_name: Option<String>,
    pub now_delay_ms: Option<u64>,
    pub all_failed: bool,
    pub members: Vec<GroupRuntimeMemberDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupDelayTestMemberDto {
    pub node_id: Option<String>,
    pub mihomo_name: String,
    pub display_name: String,
    pub alive: bool,
    pub delay_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupDelayTestResp {
    pub group_id: String,
    pub mihomo_name: String,
    pub test_url: String,
    pub timeout_ms: u32,
    pub tested_count: usize,
    pub alive_count: usize,
    pub now: Option<String>,
    pub now_display_name: Option<String>,
    pub members: Vec<GroupDelayTestMemberDto>,
}

#[derive(Debug, Deserialize)]
pub struct CreateGroupReq {
    pub name: String,
    pub group_type: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub filter: GroupFilter,
    #[serde(default)]
    pub include_node_ids: Vec<String>,
    #[serde(default)]
    pub exclude_node_ids: Vec<String>,
    #[serde(default)]
    pub priority_node_ids: Vec<String>,
    #[serde(default)]
    pub test_url: Option<String>,
    #[serde(default)]
    pub expected_status: Option<String>,
    #[serde(default = "default_group_interval_secs")]
    pub interval_secs: i64,
    #[serde(default = "default_group_timeout_ms")]
    pub timeout_ms: i64,
    #[serde(default = "default_group_tolerance_ms")]
    pub tolerance_ms: i64,
    #[serde(default)]
    pub lazy: bool,
    #[serde(default = "default_group_max_failed_times")]
    pub max_failed_times: i64,
    #[serde(default)]
    pub lb_strategy: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateGroupReq {
    pub name: Option<String>,
    pub group_type: Option<String>,
    pub enabled: Option<bool>,
    pub description: Option<String>,
    pub filter: Option<GroupFilter>,
    pub include_node_ids: Option<Vec<String>>,
    pub exclude_node_ids: Option<Vec<String>>,
    pub priority_node_ids: Option<Vec<String>>,
    pub test_url: Option<String>,
    pub expected_status: Option<String>,
    pub interval_secs: Option<i64>,
    pub timeout_ms: Option<i64>,
    pub tolerance_ms: Option<i64>,
    pub lazy: Option<bool>,
    pub max_failed_times: Option<i64>,
    pub lb_strategy: Option<String>,
    pub port: Option<u16>,
}

#[derive(Debug, Deserialize)]
pub struct PreviewGroupReq {
    #[serde(default = "default_group_type")]
    pub group_type: String,
    #[serde(default)]
    pub filter: GroupFilter,
    #[serde(default)]
    pub include_node_ids: Vec<String>,
    #[serde(default)]
    pub exclude_node_ids: Vec<String>,
    #[serde(default)]
    pub priority_node_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewGroupResp {
    pub member_count: usize,
    pub is_empty: bool,
    pub members: Vec<GroupMemberDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct DelayTestGroupReq {
    pub url: Option<String>,
    pub timeout_ms: Option<u32>,
}

fn default_group_interval_secs() -> i64 {
    300
}

fn default_group_timeout_ms() -> i64 {
    5000
}

fn default_group_tolerance_ms() -> i64 {
    50
}

fn default_group_max_failed_times() -> i64 {
    3
}

fn default_group_type() -> String {
    "url-test".to_string()
}

// --- Client Connection Logs DTOs ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveConnectionDto {
    pub id: String,
    pub started_at: String,
    pub duration_ms: i64,
    pub source_ip: String,
    pub source_port: u16,
    pub inbound_port: u16,
    pub inbound_kind: String, // "node" | "group" | "unknown"
    pub inbound_type: String,
    pub network: String,
    pub target_host: String,
    pub target_ip: String,
    pub target_port: u16,
    pub group_name: Option<String>,
    pub node_mihomo_name: String,
    pub node_display_name: String,
    pub subscription_name: Option<String>,
    pub chains: Vec<String>,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub upload_speed_bps: u64,
    pub download_speed_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveConnectionsSnapshot {
    pub collected_at: String,
    pub collector_enabled: bool,
    pub mihomo_available: bool,
    pub active_count: usize,
    pub upload_speed_bps: u64,
    pub download_speed_bps: u64,
    pub upload_total_bytes: u64,
    pub download_total_bytes: u64,
    pub mihomo_memory_bytes: u64,
    pub dropped_log_count: u64,
    pub items: Vec<ActiveConnectionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionLogDto {
    pub id: i64,
    pub conn_id: String,
    pub started_at: String,
    pub closed_at: String,
    pub duration_ms: i64,
    pub source_ip: String,
    pub source_port: u16,
    pub inbound_port: u16,
    pub inbound_kind: String,
    pub inbound_type: String,
    pub network: String,
    pub target_host: String,
    pub target_ip: String,
    pub target_port: u16,
    pub group_name: Option<String>,
    pub node_mihomo_name: String,
    pub node_display_name: String,
    pub subscription_name: Option<String>,
    pub chains: Vec<String>,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopSourceStat {
    pub source_ip: String,
    pub connections: i64,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopPortStat {
    pub inbound_port: u16,
    pub inbound_kind: String,
    pub label: String,
    pub connections: i64,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionStatsDto {
    pub total_connections: i64,
    pub total_upload_bytes: u64,
    pub total_download_bytes: u64,
    pub unique_source_ips: i64,
    pub db_total_rows: i64,
    pub db_file_size_bytes: u64,
    pub retention_days: i64,
    pub max_rows: i64,
    pub collector_enabled: bool,
    pub dropped_log_count: u64,
    pub top_sources: Vec<TopSourceStat>,
    pub top_ports: Vec<TopPortStat>,
}
