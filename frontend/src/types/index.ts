export interface ApiResponse<T> {
  data: T | null;
  meta: { request_id: string };
  error: {
    code: string;
    message: string;
    details: Record<string, unknown>;
  } | null;
}

export interface PaginatedResponse<T> {
  items: T[];
  total: number;
  page: number;
  page_size: number;
}

export interface SetupStatusDto {
  needs_setup: boolean;
  version: string;
  public_host: string;
  brand: string;
}

export interface SetupCompleteDto {
  username: string;
  csrf_token: string;
}

export interface StaticInvalidLine {
  line: number;
  reason: string;
}

export interface StaticPreviewEntry {
  name: string;
  protocol: string;
  server: string;
  port: number;
  has_auth: boolean;
}

export interface StaticParsePreviewResp {
  valid_count: number;
  invalid_lines: StaticInvalidLine[];
  protocols: Record<string, number>;
  preview: StaticPreviewEntry[];
}

export interface SubscriptionDto {
  id: string;
  short_code: string;
  name: string;
  source_type: 'direct_yaml' | 'sub_store' | 'static_list' | string;
  sub_store_ref_redacted: string;
  output_format: string;
  static_default_protocol?: 'http' | 'socks5' | string;
  static_line_count?: number;
  enabled: boolean;
  sync_interval_minutes: number;
  last_attempt_at: string | null;
  last_success_at: string | null;
  last_error_code: string | null;
  last_error_message: string | null;
  last_node_count: number;
  active_node_count: number;
  allocated_port_count: number;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

export interface FetchTestResult {
  ok: boolean;
  resolved_url_redacted: string;
  http_status: number | null;
  content_type: string | null;
  byte_size: number;
  proxy_count: number;
  protocols: Record<string, number>;
  error_code: string | null;
  error_message: string | null;
}

export interface NodeDto {
  id: string;
  subscription_id: string;
  subscription_name: string;
  subscription_short_code: string;
  source_node_id: string | null;
  logical_key: string;
  config_fingerprint: string;
  display_name: string;
  mihomo_name: string;
  protocol: string;
  server: string;
  server_port: number;
  config_summary: Record<string, unknown>;
  incompatible_reason: string | null;
  status: 'ACTIVE' | 'MISSING' | 'DELETED' | 'INCOMPATIBLE' | 'IDENTITY_AMBIGUOUS' | string;
  enabled: boolean;
  local_port: number | null;
  port_status: string | null;
  region_code: string | null;
  region_name: string | null;
  region_source: 'geoip' | 'name' | string | null;
  latest_listener_status: string | null;
  latest_proxy_status: string | null;
  latest_latency_ms: number | null;
  latest_egress_ip: string | null;
  egress_checked_at: string | null;
  udp_configured: boolean;
  udp_ok: boolean | null;
  udp_checked_at: string | null;
  latest_checked_at: string | null;
  first_seen_at: string;
  last_seen_at: string;
  missing_since: string | null;
  deleted_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface NodeHistoryRow {
  id: string;
  node_id: string;
  sync_run_id: string | null;
  event_type: string;
  old_status: string | null;
  new_status: string | null;
  old_display_name: string | null;
  new_display_name: string | null;
  old_fingerprint: string | null;
  new_fingerprint: string | null;
  details_redacted: string | null;
  created_at: string;
}

export interface PortDto {
  port: number;
  status: 'allocated' | 'reserved' | 'free' | 'conflict' | string;
  port_kind?: 'node' | 'group' | 'unassigned' | string;
  listen_ip: string;
  lan_ip: string;
  local_http_proxy: string;
  local_socks5_proxy: string;
  lan_http_proxy: string;
  lan_socks5_proxy: string;
  auth_enabled: boolean;
  node_id: string | null;
  node_display_name: string | null;
  node_mihomo_name: string | null;
  node_protocol: string | null;
  node_status: string | null;
  node_enabled: boolean | null;
  group_id?: string | null;
  group_name?: string | null;
  group_type?: string | null;
  subscription_id: string | null;
  subscription_name: string | null;
  region_code: string | null;
  region_name: string | null;
  region_source: 'geoip' | 'name' | string | null;
  latest_listener_status: string | null;
  latest_proxy_status: string | null;
  latest_latency_ms: number | null;
  latest_egress_ip: string | null;
  udp_configured: boolean | null;
  udp_ok: boolean | null;
  udp_checked_at: string | null;
  allocated_at: string | null;
  reserved_until: string | null;
  released_at: string | null;
}

export interface PortCredentialsDto {
  port: number;
  listen_ip?: string;
  auth_enabled?: boolean;
  username: string;
  password: string;
  local_http_url: string;
  local_socks5_url: string;
  lan_http_url: string;
  lan_socks5_url: string;
  curl_http_example: string;
  curl_socks5_example: string;
}

export interface SyncRunRow {
  id: string;
  subscription_id: string | null;
  subscription_name: string | null;
  trigger_type: string;
  mode: string;
  started_at: string;
  finished_at: string | null;
  status: string;
  source_node_count: number;
  added_count: number;
  modified_count: number;
  renamed_count: number;
  missing_count: number;
  recovered_count: number;
  deleted_count: number;
  incompatible_count: number;
  ambiguous_count: number;
  error_code: string | null;
  error_message_redacted: string | null;
  diff_summary_json: string | null;
  config_revision_id: string | null;
}

export interface NodeHealthCheckRow {
  id: string;
  node_id: string;
  checked_at: string;
  listener_status: string;
  proxy_status: string;
  http_ok: boolean;
  socks5_ok: boolean;
  udp_ok: boolean | null;
  latency_ms: number | null;
  test_target: string;
  egress_ip: string | null;
  egress_country_code: string | null;
  egress_region: string | null;
  error_code: string | null;
  error_message_redacted: string | null;
}

export interface RegionOptionDto {
  code: string;
  name: string;
  count: number;
}

export interface ConfigRevisionRow {
  id: string;
  revision: number;
  config_hash: string;
  file_path: string;
  node_count: number;
  listener_count: number;
  created_at: string;
  applied_at: string | null;
  status: string;
  failure_reason: string | null;
}

export interface AuditLogRow {
  id: string;
  actor: string;
  request_id: string;
  action: string;
  target_type: string;
  target_id: string | null;
  result: string;
  summary_redacted: string;
  created_at: string;
}

export interface CooldownEntryDto {
  port: number;
  consecutive_failures: number;
  total_failures: number;
  cooldown_until: string;
  remaining_seconds: number;
  last_failure_reason: string | null;
  last_reporter_ip: string | null;
  last_reported_at: string | null;
}

export interface SystemSettings {
  port_pool_start: number;
  port_pool_end: number;
  group_port_pool_start: number;
  group_port_pool_end: number;
  delete_grace_hours: number;
  default_sync_interval_minutes: number;
  listen_ip: string;
  lan_ip: string;
  proxy_auth_enabled: boolean;
  bypass_private_network: boolean;
  external_api_enabled: boolean;
  external_api_ip_whitelist: string;
  external_api_cooldown_base_secs: number;
  external_api_cooldown_max_secs: number;
  external_api_failure_threshold: number;
  external_api_expose_proxy_credentials: boolean;
  health_check_interval_minutes: number;
  health_check_target: string;
  drop_protection_threshold_pct: number;
  sub_store_base_url: string;
  log_retention_days: number;
  backup_keep_count: number;
  connection_log_enabled: boolean;
  connection_log_retention_days: number;
  connection_log_max_rows: number;
  connection_log_sample_interval_ms: number;
  connection_log_ignore_internal: boolean;
  system_state: string;
}

export interface SystemStatus {
  api: { status: string; bind_addr: string; version: string };
  system_state: string;
  lan_ip: string;
  listen_ip: string;
  mihomo: {
    binary_path: string;
    binary_exists: boolean;
    running: boolean;
    pid: number | null;
    controller_url: string;
    controller_healthy: boolean;
    version: string | null;
    active_listener_count: number;
    active_ports_sample: number[];
    current_config_exists: boolean;
  };
  sub_store: { base_url: string; reachable: boolean };
  external_api?: {
    enabled: boolean;
    bind_addr: string;
    cooldown_count: number;
    docs_url: string;
    openapi_url: string;
  };
  counts: {
    subscriptions_total: number;
    subscriptions_enabled: number;
    nodes_active: number;
    nodes_missing: number;
    nodes_incompatible: number;
    nodes_ambiguous: number;
    ports_allocated: number;
    ports_reserved: number;
    ports_conflict: number;
    port_pool_capacity: number;
  };
}

export interface GroupFilter {
  regions: string[];
  subscription_ids: string[];
  protocols: string[];
  include_keywords: string[];
  exclude_keywords: string[];
  name_regex?: string | null;
  exclude_notice: boolean;
  match_all?: boolean;
  udp_only?: boolean;
}

export interface ProxyGroupDto {
  id: string;
  name: string;
  mihomo_name: string;
  group_type: 'url-test' | 'fallback' | 'load-balance' | string;
  enabled: boolean;
  description: string | null;
  filter: GroupFilter;
  include_node_ids: string[];
  exclude_node_ids: string[];
  priority_node_ids: string[];
  test_url: string;
  expected_status: string | null;
  interval_secs: number;
  timeout_ms: number;
  tolerance_ms: number;
  lazy: boolean;
  max_failed_times: number;
  lb_strategy: string | null;
  port: number | null;
  listen_ip: string;
  lan_ip: string;
  local_http_proxy: string | null;
  local_socks5_proxy: string | null;
  lan_http_proxy: string | null;
  lan_socks5_proxy: string | null;
  auth_enabled: boolean;
  member_count: number;
  is_empty: boolean;
  mihomo_available: boolean;
  runtime_now: string | null;
  runtime_now_display_name: string | null;
  runtime_now_delay_ms: number | null;
  runtime_alive_count: number | null;
  created_at: string;
  updated_at: string;
}

export interface GroupMemberDto {
  node_id: string;
  mihomo_name: string;
  display_name: string;
  subscription_id: string;
  subscription_name: string;
  subscription_short_code: string;
  protocol: string;
  local_port: number;
  region_code: string | null;
  region_name: string | null;
  region_source: 'geoip' | 'name' | string | null;
  latest_latency_ms: number | null;
  latest_proxy_status: string | null;
  udp_configured: boolean;
  udp_ok: boolean | null;
}

export interface GroupDetailDto extends ProxyGroupDto {
  members: GroupMemberDto[];
  warnings: string[];
}

export interface PreviewGroupResp {
  member_count: number;
  is_empty: boolean;
  members: GroupMemberDto[];
  warnings: string[];
}

export interface GroupRuntimeMemberDto {
  node_id: string | null;
  mihomo_name: string;
  display_name: string;
  subscription_name: string | null;
  alive: boolean;
  last_delay_ms: number | null;
  last_tested_at: string | null;
  is_current: boolean;
  udp_configured?: boolean | null;
  udp_ok?: boolean | null;
}

export interface GroupRuntimeDto {
  group_id: string;
  mihomo_name: string;
  mihomo_available: boolean;
  now: string | null;
  now_display_name: string | null;
  now_delay_ms: number | null;
  all_failed: boolean;
  members: GroupRuntimeMemberDto[];
}

export interface GroupDelayTestMemberDto {
  node_id: string | null;
  mihomo_name: string;
  display_name: string;
  alive: boolean;
  delay_ms: number | null;
}

export interface GroupDelayTestResp {
  group_id: string;
  mihomo_name: string;
  test_url: string;
  timeout_ms: number;
  tested_count: number;
  alive_count: number;
  now: string | null;
  now_display_name: string | null;
  members: GroupDelayTestMemberDto[];
}

export interface ActiveConnectionDto {
  id: string;
  started_at: string;
  duration_ms: number;
  source_ip: string;
  source_port: number;
  inbound_port: number;
  inbound_kind: 'node' | 'group' | 'unknown' | string;
  inbound_type: string;
  network: string;
  target_host: string;
  target_ip: string;
  target_port: number;
  group_name: string | null;
  node_mihomo_name: string;
  node_display_name: string;
  subscription_name: string | null;
  chains: string[];
  upload_bytes: number;
  download_bytes: number;
  upload_speed_bps: number;
  download_speed_bps: number;
}

export interface ActiveConnectionsResponse {
  collected_at: string;
  collector_enabled: boolean;
  mihomo_available: boolean;
  active_count: number;
  upload_speed_bps: number;
  download_speed_bps: number;
  upload_total_bytes: number;
  download_total_bytes: number;
  mihomo_memory_bytes: number;
  dropped_log_count: number;
  items: ActiveConnectionDto[];
}

export interface ConnectionLogDto {
  id: number;
  conn_id: string;
  started_at: string;
  closed_at: string;
  duration_ms: number;
  source_ip: string;
  source_port: number;
  inbound_port: number;
  inbound_kind: 'node' | 'group' | 'unknown' | string;
  inbound_type: string;
  network: string;
  target_host: string;
  target_ip: string;
  target_port: number;
  group_name: string | null;
  node_mihomo_name: string;
  node_display_name: string;
  subscription_name: string | null;
  chains: string[];
  upload_bytes: number;
  download_bytes: number;
}

export interface TopSourceStatDto {
  source_ip: string;
  connections: number;
  upload_bytes: number;
  download_bytes: number;
}

export interface TopPortStatDto {
  inbound_port: number;
  inbound_kind: 'node' | 'group' | 'unknown' | string;
  label: string;
  connections: number;
  upload_bytes: number;
  download_bytes: number;
}

export interface ConnectionStatsResponse {
  total_connections: number;
  total_upload_bytes: number;
  total_download_bytes: number;
  unique_source_ips: number;
  db_total_rows: number;
  db_file_size_bytes: number;
  retention_days: number;
  max_rows: number;
  collector_enabled: boolean;
  dropped_log_count: number;
  top_sources: TopSourceStatDto[];
  top_ports: TopPortStatDto[];
}
