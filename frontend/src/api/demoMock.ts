import type { ApiClient } from './client';
import type {
  ActiveConnectionDto,
  ActiveConnectionsResponse,
  AuditLogRow,
  ConfigRevisionRow,
  ConnectionLogDto,
  ConnectionStatsResponse,
  CooldownEntryDto,
  FetchTestResult,
  GroupDelayTestResp,
  GroupDetailDto,
  GroupFilter,
  GroupMemberDto,
  GroupRuntimeDto,
  NodeDto,
  NodeHealthCheckRow,
  NodeHistoryRow,
  PaginatedResponse,
  PortCredentialsDto,
  PortDto,
  PreviewGroupResp,
  ProxyGroupDto,
  RegionOptionDto,
  StaticParsePreviewResp,
  SubscriptionDto,
  SyncRunRow,
  SystemSettings,
  SystemStatus,
} from '../types';

const nowIso = (offsetMs = 0) => new Date(Date.now() + offsetMs).toISOString();
const delay = (ms = 120) => new Promise<void>((r) => setTimeout(r, ms));

let demoProxyUser = 'pv_demo8k4x';
let demoProxyPass = 'PvDemo!9xK2mQ7wR';
let revisionCounter = 18;

const demoSettings: SystemSettings = {
  port_pool_start: 20000,
  port_pool_end: 29999,
  group_port_pool_start: 30000,
  group_port_pool_end: 30999,
  delete_grace_hours: 48,
  default_sync_interval_minutes: 360,
  listen_ip: '0.0.0.0',
  lan_ip: '192.168.10.24',
  proxy_auth_enabled: true,
  bypass_private_network: true,
  external_api_enabled: true,
  external_api_ip_whitelist: '127.0.0.1/32,::1/128,192.168.0.0/16,10.0.0.0/8',
  external_api_cooldown_base_secs: 60,
  external_api_cooldown_max_secs: 1800,
  external_api_failure_threshold: 2,
  external_api_expose_proxy_credentials: false,
  health_check_interval_minutes: 30,
  health_check_target: 'http://cp.cloudflare.com/generate_204',
  drop_protection_threshold_pct: 50,
  sub_store_base_url: 'http://127.0.0.1:3001',
  log_retention_days: 14,
  backup_keep_count: 20,
  connection_log_enabled: true,
  connection_log_retention_days: 7,
  connection_log_max_rows: 500000,
  connection_log_sample_interval_ms: 1000,
  connection_log_ignore_internal: true,
  system_state: 'healthy',
};

const demoSubscriptions: SubscriptionDto[] = [
  {
    id: 'sub-us-res',
    short_code: 'USR',
    name: 'US Residential Pool',
    source_type: 'static_list',
    sub_store_ref_redacted: 'static_list (18 entries)',
    output_format: 'mihomo',
    static_default_protocol: 'http',
    static_line_count: 18,
    enabled: true,
    sync_interval_minutes: 360,
    last_attempt_at: nowIso(-18 * 60_000),
    last_success_at: nowIso(-18 * 60_000),
    last_error_code: null,
    last_error_message: null,
    last_node_count: 18,
    active_node_count: 18,
    allocated_port_count: 18,
    created_at: nowIso(-12 * 86400_000),
    updated_at: nowIso(-18 * 60_000),
    deleted_at: null,
  },
  {
    id: 'sub-eu-dc',
    short_code: 'EUD',
    name: 'EU Datacenter Pool',
    source_type: 'static_list',
    sub_store_ref_redacted: 'static_list (16 entries)',
    output_format: 'mihomo',
    static_default_protocol: 'socks5',
    static_line_count: 16,
    enabled: true,
    sync_interval_minutes: 360,
    last_attempt_at: nowIso(-42 * 60_000),
    last_success_at: nowIso(-42 * 60_000),
    last_error_code: null,
    last_error_message: null,
    last_node_count: 16,
    active_node_count: 15,
    allocated_port_count: 15,
    created_at: nowIso(-9 * 86400_000),
    updated_at: nowIso(-42 * 60_000),
    deleted_at: null,
  },
  {
    id: 'sub-apac-feed',
    short_code: 'APAC',
    name: 'APAC Multi-Protocol Feed',
    source_type: 'direct_yaml',
    sub_store_ref_redacted: 'https://feeds.porvel-demo.example/apac-pool.yaml?token=***',
    output_format: 'mihomo',
    static_default_protocol: 'http',
    static_line_count: 0,
    enabled: true,
    sync_interval_minutes: 180,
    last_attempt_at: nowIso(-7 * 60_000),
    last_success_at: nowIso(-7 * 60_000),
    last_error_code: null,
    last_error_message: null,
    last_node_count: 14,
    active_node_count: 13,
    allocated_port_count: 13,
    created_at: nowIso(-6 * 86400_000),
    updated_at: nowIso(-7 * 60_000),
    deleted_at: null,
  },
];

interface SeedSpec {
  subId: string;
  subName: string;
  shortCode: string;
  regionCode: string;
  regionName: string;
  city: string;
  protocol: string;
  count: number;
  baseLatency: number;
  ipPrefix: string;
  serverDomain: string;
}

const NODE_SEEDS: SeedSpec[] = [
  {
    subId: 'sub-us-res',
    subName: 'US Residential Pool',
    shortCode: 'USR',
    regionCode: 'US',
    regionName: 'United States',
    city: 'Virginia',
    protocol: 'http',
    count: 10,
    baseLatency: 46,
    ipPrefix: '198.51.100',
    serverDomain: 'us-east.res-gw.example',
  },
  {
    subId: 'sub-us-res',
    subName: 'US Residential Pool',
    shortCode: 'USR',
    regionCode: 'US',
    regionName: 'United States',
    city: 'California',
    protocol: 'socks5',
    count: 8,
    baseLatency: 68,
    ipPrefix: '198.51.100',
    serverDomain: 'us-west.res-gw.example',
  },
  {
    subId: 'sub-eu-dc',
    subName: 'EU Datacenter Pool',
    shortCode: 'EUD',
    regionCode: 'GB',
    regionName: 'United Kingdom',
    city: 'London',
    protocol: 'socks5',
    count: 8,
    baseLatency: 84,
    ipPrefix: '203.0.113',
    serverDomain: 'uk-lon.dc-pool.example',
  },
  {
    subId: 'sub-eu-dc',
    subName: 'EU Datacenter Pool',
    shortCode: 'EUD',
    regionCode: 'DE',
    regionName: 'Germany',
    city: 'Frankfurt',
    protocol: 'http',
    count: 8,
    baseLatency: 92,
    ipPrefix: '203.0.113',
    serverDomain: 'de-fra.dc-pool.example',
  },
  {
    subId: 'sub-apac-feed',
    subName: 'APAC Multi-Protocol Feed',
    shortCode: 'APAC',
    regionCode: 'JP',
    regionName: 'Japan',
    city: 'Tokyo',
    protocol: 'vless',
    count: 6,
    baseLatency: 34,
    ipPrefix: '192.0.2',
    serverDomain: 'jp-tyo.edge-feed.example',
  },
  {
    subId: 'sub-apac-feed',
    subName: 'APAC Multi-Protocol Feed',
    shortCode: 'APAC',
    regionCode: 'SG',
    regionName: 'Singapore',
    city: 'Singapore',
    protocol: 'trojan',
    count: 4,
    baseLatency: 49,
    ipPrefix: '192.0.2',
    serverDomain: 'sg-sin.edge-feed.example',
  },
  {
    subId: 'sub-apac-feed',
    subName: 'APAC Multi-Protocol Feed',
    shortCode: 'APAC',
    regionCode: 'HK',
    regionName: 'Hong Kong',
    city: 'Hong Kong',
    protocol: 'hysteria2',
    count: 4,
    baseLatency: 26,
    ipPrefix: '192.0.2',
    serverDomain: 'hk-hkg.edge-feed.example',
  },
];

const demoNodes: NodeDto[] = [];
let portCursor = 20001;
let nodeIdx = 0;

for (const seed of NODE_SEEDS) {
  for (let i = 1; i <= seed.count; i += 1) {
    nodeIdx += 1;
    const isMissing = nodeIdx === 34; // 1 EU node missing
    const isIncompatible = nodeIdx === 48; // 1 APAC node incompatible
    const status = isMissing ? 'MISSING' : isIncompatible ? 'INCOMPATIBLE' : 'ACTIVE';
    const localPort = isIncompatible ? null : portCursor++;
    const latency = status === 'ACTIVE' ? seed.baseLatency + ((nodeIdx * 13) % 45) : null;
    const udpConfigured = seed.protocol !== 'http';
    const udpOk = !udpConfigured ? false : nodeIdx % 7 === 0 ? null : nodeIdx % 5 !== 0;
    const egressIp = status === 'ACTIVE' ? `${seed.ipPrefix}.${(nodeIdx * 3) % 240 + 10}` : null;
    const labelNum = String(i).padStart(2, '0');
    const displayName = `${seed.regionCode}-${seed.city}-${labelNum}`;
    const mihomoName = `${seed.shortCode}_${displayName}_${localPort ?? 'quarantine'}`;

    demoNodes.push({
      id: `node-${String(nodeIdx).padStart(3, '0')}`,
      subscription_id: seed.subId,
      subscription_name: seed.subName,
      subscription_short_code: seed.shortCode,
      source_node_id: `src-${nodeIdx}`,
      logical_key: `${seed.subId}:${seed.protocol}:${seed.serverDomain}:${8000 + nodeIdx}`,
      config_fingerprint: `sha256:${(0x10000000 + nodeIdx * 7919).toString(16)}a4f9c2e8b103d7`,
      display_name: displayName,
      mihomo_name: mihomoName,
      protocol: seed.protocol,
      server: seed.serverDomain,
      server_port: seed.protocol === 'http' ? 8080 + i : seed.protocol === 'socks5' ? 1080 + i : 443,
      config_summary: {
        type: seed.protocol,
        server: seed.serverDomain,
        port: seed.protocol === 'http' ? 8080 + i : 443,
        udp: udpConfigured,
        tls: seed.protocol !== 'http' && seed.protocol !== 'socks5',
      },
      incompatible_reason: isIncompatible ? 'unsupported cipher parameter rejected by Mihomo validator' : null,
      status,
      enabled: status === 'ACTIVE',
      local_port: localPort,
      port_status: isMissing ? 'reserved' : isIncompatible ? null : 'allocated',
      region_code: seed.regionCode,
      region_name: seed.regionName,
      region_source: status === 'ACTIVE' ? 'geoip' : 'name',
      latest_listener_status: status === 'ACTIVE' ? 'listener_up' : null,
      latest_proxy_status: status === 'ACTIVE' ? 'proxy_connectivity_ok' : null,
      latest_latency_ms: latency,
      latest_egress_ip: egressIp,
      egress_checked_at: status === 'ACTIVE' ? nowIso(-nodeIdx * 45_000) : null,
      udp_configured: udpConfigured,
      udp_ok: udpOk,
      udp_checked_at: udpOk !== null ? nowIso(-nodeIdx * 60_000) : null,
      latest_checked_at: status === 'ACTIVE' ? nowIso(-nodeIdx * 45_000) : null,
      first_seen_at: nowIso(-10 * 86400_000),
      last_seen_at: nowIso(-10 * 60_000),
      missing_since: isMissing ? nowIso(-3 * 3600_000) : null,
      deleted_at: null,
      created_at: nowIso(-10 * 86400_000),
      updated_at: nowIso(-nodeIdx * 30_000),
    });
  }
}

interface InternalGroup {
  id: string;
  name: string;
  mihomo_name: string;
  group_type: string;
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
  port: number;
  created_at: string;
  updated_at: string;
}

const demoGroups: InternalGroup[] = [
  {
    id: 'grp-us-fast',
    name: 'US Lowest Latency',
    mihomo_name: 'GRP_US_LOWEST_LATENCY',
    group_type: 'url-test',
    enabled: true,
    description: 'Auto-selects lowest latency US residential endpoint',
    filter: {
      regions: ['US'],
      subscription_ids: [],
      protocols: [],
      include_keywords: [],
      exclude_keywords: [],
      name_regex: null,
      exclude_notice: true,
      match_all: false,
      udp_only: false,
    },
    include_node_ids: [],
    exclude_node_ids: [],
    priority_node_ids: [],
    test_url: 'http://cp.cloudflare.com/generate_204',
    expected_status: '204',
    interval_secs: 180,
    timeout_ms: 4000,
    tolerance_ms: 40,
    lazy: false,
    max_failed_times: 3,
    lb_strategy: null,
    port: 30001,
    created_at: nowIso(-8 * 86400_000),
    updated_at: nowIso(-3600_000),
  },
  {
    id: 'grp-eu-failover',
    name: 'EU Failover',
    mihomo_name: 'GRP_EU_FAILOVER',
    group_type: 'fallback',
    enabled: true,
    description: 'Ordered UK & Germany datacenter failover pool',
    filter: {
      regions: ['GB', 'DE'],
      subscription_ids: [],
      protocols: [],
      include_keywords: [],
      exclude_keywords: [],
      name_regex: null,
      exclude_notice: true,
      match_all: false,
      udp_only: false,
    },
    include_node_ids: [],
    exclude_node_ids: [],
    priority_node_ids: ['node-019', 'node-027'],
    test_url: 'http://cp.cloudflare.com/generate_204',
    expected_status: '204',
    interval_secs: 300,
    timeout_ms: 5000,
    tolerance_ms: 50,
    lazy: false,
    max_failed_times: 2,
    lb_strategy: null,
    port: 30002,
    created_at: nowIso(-7 * 86400_000),
    updated_at: nowIso(-2 * 3600_000),
  },
  {
    id: 'grp-global-rr',
    name: 'Global Round-Robin',
    mihomo_name: 'GRP_GLOBAL_RR',
    group_type: 'load-balance',
    enabled: true,
    description: 'Distributes scraping & API requests evenly across all active endpoints',
    filter: {
      regions: [],
      subscription_ids: [],
      protocols: [],
      include_keywords: [],
      exclude_keywords: [],
      name_regex: null,
      exclude_notice: true,
      match_all: true,
      udp_only: false,
    },
    include_node_ids: [],
    exclude_node_ids: [],
    priority_node_ids: [],
    test_url: 'http://cp.cloudflare.com/generate_204',
    expected_status: '204',
    interval_secs: 300,
    timeout_ms: 5000,
    tolerance_ms: 50,
    lazy: false,
    max_failed_times: 3,
    lb_strategy: 'round-robin',
    port: 30003,
    created_at: nowIso(-5 * 86400_000),
    updated_at: nowIso(-5 * 3600_000),
  },
  {
    id: 'grp-apac-sticky',
    name: 'APAC Sticky',
    mihomo_name: 'GRP_APAC_STICKY',
    group_type: 'load-balance',
    enabled: true,
    description: 'Session-sticky APAC edge pool (JP / SG / HK)',
    filter: {
      regions: ['JP', 'SG', 'HK'],
      subscription_ids: [],
      protocols: [],
      include_keywords: [],
      exclude_keywords: [],
      name_regex: null,
      exclude_notice: true,
      match_all: false,
      udp_only: false,
    },
    include_node_ids: [],
    exclude_node_ids: [],
    priority_node_ids: [],
    test_url: 'http://cp.cloudflare.com/generate_204',
    expected_status: '204',
    interval_secs: 240,
    timeout_ms: 4500,
    tolerance_ms: 50,
    lazy: true,
    max_failed_times: 3,
    lb_strategy: 'sticky-sessions',
    port: 30004,
    created_at: nowIso(-4 * 86400_000),
    updated_at: nowIso(-1800_000),
  },
];

function matchNodesForFilter(
  filter: GroupFilter,
  includeIds: string[] = [],
  excludeIds: string[] = [],
  priorityIds: string[] = []
): NodeDto[] {
  const excluded = new Set(excludeIds);
  const included = new Set(includeIds);
  let regex: RegExp | null = null;
  if (filter.name_regex?.trim()) {
    try {
      regex = new RegExp(filter.name_regex.trim(), 'i');
    } catch {
      regex = null;
    }
  }
  const matched = demoNodes.filter((n) => {
    if (n.status !== 'ACTIVE' || !n.enabled || !n.local_port) return false;
    if (excluded.has(n.id)) return false;
    if (included.has(n.id)) return true;

    const hasExplicitCriteria =
      filter.regions.length > 0 ||
      filter.subscription_ids.length > 0 ||
      filter.protocols.length > 0 ||
      filter.include_keywords.length > 0 ||
      Boolean(regex) ||
      Boolean(filter.udp_only);

    if (!filter.match_all && !hasExplicitCriteria) return false;

    if (filter.regions.length > 0 && (!n.region_code || !filter.regions.includes(n.region_code))) {
      return false;
    }
    if (
      filter.subscription_ids.length > 0 &&
      !filter.subscription_ids.includes(n.subscription_id)
    ) {
      return false;
    }
    if (filter.protocols.length > 0 && !filter.protocols.includes(n.protocol)) {
      return false;
    }
    if (filter.udp_only && n.udp_ok !== true) {
      return false;
    }
    if (
      filter.include_keywords.length > 0 &&
      !filter.include_keywords.some((kw) => n.display_name.toLowerCase().includes(kw.toLowerCase()))
    ) {
      return false;
    }
    if (
      filter.exclude_keywords.length > 0 &&
      filter.exclude_keywords.some((kw) => n.display_name.toLowerCase().includes(kw.toLowerCase()))
    ) {
      return false;
    }
    if (regex && !regex.test(n.display_name)) {
      return false;
    }
    return true;
  });

  if (priorityIds.length > 0) {
    const order = new Map(priorityIds.map((id, idx) => [id, idx]));
    matched.sort((a, b) => (order.get(a.id) ?? 9999) - (order.get(b.id) ?? 9999));
  }
  return matched;
}

function toGroupMember(n: NodeDto): GroupMemberDto {
  return {
    node_id: n.id,
    mihomo_name: n.mihomo_name,
    display_name: n.display_name,
    subscription_id: n.subscription_id,
    subscription_name: n.subscription_name,
    subscription_short_code: n.subscription_short_code,
    protocol: n.protocol,
    local_port: n.local_port ?? 20001,
    region_code: n.region_code,
    region_name: n.region_name,
    region_source: n.region_source,
    latest_latency_ms: n.latest_latency_ms,
    latest_proxy_status: n.latest_proxy_status,
    udp_configured: n.udp_configured,
    udp_ok: n.udp_ok,
  };
}

function toProxyGroupDto(g: InternalGroup): ProxyGroupDto {
  const members = matchNodesForFilter(
    g.filter,
    g.include_node_ids,
    g.exclude_node_ids,
    g.priority_node_ids
  );
  const sortedByLatency = [...members].sort(
    (a, b) => (a.latest_latency_ms ?? 999) - (b.latest_latency_ms ?? 999)
  );
  const current = g.group_type === 'url-test' ? sortedByLatency[0] : members[0];
  return {
    ...g,
    listen_ip: demoSettings.listen_ip,
    lan_ip: demoSettings.lan_ip,
    local_http_proxy: `http://127.0.0.1:${g.port}`,
    local_socks5_proxy: `socks5://127.0.0.1:${g.port}`,
    lan_http_proxy: `http://${demoSettings.lan_ip}:${g.port}`,
    lan_socks5_proxy: `socks5://${demoSettings.lan_ip}:${g.port}`,
    auth_enabled: demoSettings.proxy_auth_enabled,
    member_count: members.length,
    is_empty: members.length === 0,
    mihomo_available: true,
    runtime_now: g.group_type === 'load-balance' ? null : current?.mihomo_name ?? null,
    runtime_now_display_name: g.group_type === 'load-balance' ? null : current?.display_name ?? null,
    runtime_now_delay_ms: g.group_type === 'load-balance' ? null : current?.latest_latency_ms ?? null,
    runtime_alive_count: members.length,
  };
}

const demoSyncRuns: SyncRunRow[] = [
  {
    id: 'run-demo-006',
    subscription_id: 'sub-apac-feed',
    subscription_name: 'APAC Multi-Protocol Feed',
    trigger_type: 'scheduled',
    mode: 'apply',
    started_at: nowIso(-7 * 60_000),
    finished_at: nowIso(-7 * 60_000 + 2400),
    status: 'succeeded',
    source_node_count: 14,
    added_count: 1,
    modified_count: 2,
    renamed_count: 0,
    missing_count: 0,
    recovered_count: 0,
    deleted_count: 0,
    incompatible_count: 1,
    ambiguous_count: 0,
    error_code: null,
    error_message_redacted: null,
    diff_summary_json: JSON.stringify({ added: ['HK-Hong Kong-04'], modified: 2, incompatible: 1 }),
    config_revision_id: 'rev-18',
  },
  {
    id: 'run-demo-005',
    subscription_id: 'sub-us-res',
    subscription_name: 'US Residential Pool',
    trigger_type: 'manual',
    mode: 'apply',
    started_at: nowIso(-18 * 60_000),
    finished_at: nowIso(-18 * 60_000 + 1100),
    status: 'succeeded',
    source_node_count: 18,
    added_count: 4,
    modified_count: 0,
    renamed_count: 1,
    missing_count: 0,
    recovered_count: 0,
    deleted_count: 0,
    incompatible_count: 0,
    ambiguous_count: 0,
    error_code: null,
    error_message_redacted: null,
    diff_summary_json: JSON.stringify({ added: 4, renamed: 1, source_type: 'static_list' }),
    config_revision_id: 'rev-17',
  },
  {
    id: 'run-demo-004',
    subscription_id: 'sub-eu-dc',
    subscription_name: 'EU Datacenter Pool',
    trigger_type: 'manual',
    mode: 'apply',
    started_at: nowIso(-42 * 60_000),
    finished_at: nowIso(-42 * 60_000 + 980),
    status: 'succeeded',
    source_node_count: 16,
    added_count: 0,
    modified_count: 1,
    renamed_count: 0,
    missing_count: 1,
    recovered_count: 0,
    deleted_count: 0,
    incompatible_count: 0,
    ambiguous_count: 0,
    error_code: null,
    error_message_redacted: null,
    diff_summary_json: JSON.stringify({ missing: ['DE-Frankfurt-08'], modified: 1 }),
    config_revision_id: 'rev-16',
  },
  {
    id: 'run-demo-003',
    subscription_id: null,
    subscription_name: null,
    trigger_type: 'manual',
    mode: 'dry_run',
    started_at: nowIso(-3 * 3600_000),
    finished_at: nowIso(-3 * 3600_000 + 3100),
    status: 'succeeded',
    source_node_count: 48,
    added_count: 0,
    modified_count: 0,
    renamed_count: 0,
    missing_count: 0,
    recovered_count: 0,
    deleted_count: 0,
    incompatible_count: 1,
    ambiguous_count: 0,
    error_code: null,
    error_message_redacted: null,
    diff_summary_json: JSON.stringify({ dry_run: true, changes: 0 }),
    config_revision_id: null,
  },
];

const demoRevisions: ConfigRevisionRow[] = [
  {
    id: 'rev-18',
    revision: 18,
    config_hash: '9f84b2c1a03e7d41c9221a',
    file_path: '/data/runtime/revisions/rev-18.yaml',
    node_count: 46,
    listener_count: 50,
    created_at: nowIso(-7 * 60_000),
    applied_at: nowIso(-7 * 60_000),
    status: 'applied',
    failure_reason: null,
  },
  {
    id: 'rev-17',
    revision: 17,
    config_hash: '7c21e094ab51f004e1873c',
    file_path: '/data/runtime/revisions/rev-17.yaml',
    node_count: 45,
    listener_count: 49,
    created_at: nowIso(-18 * 60_000),
    applied_at: nowIso(-18 * 60_000),
    status: 'applied',
    failure_reason: null,
  },
  {
    id: 'rev-16',
    revision: 16,
    config_hash: '4a18d771ce2093bb89012f',
    file_path: '/data/runtime/revisions/rev-16.yaml',
    node_count: 45,
    listener_count: 49,
    created_at: nowIso(-42 * 60_000),
    applied_at: nowIso(-42 * 60_000),
    status: 'applied',
    failure_reason: null,
  },
  {
    id: 'rev-15',
    revision: 15,
    config_hash: '1b90f334890ac21177de4a',
    file_path: '/data/runtime/revisions/rev-15.yaml',
    node_count: 44,
    listener_count: 48,
    created_at: nowIso(-6 * 3600_000),
    applied_at: nowIso(-6 * 3600_000),
    status: 'applied',
    failure_reason: null,
  },
];

const demoCooldowns: CooldownEntryDto[] = [
  {
    port: 20029,
    consecutive_failures: 3,
    total_failures: 5,
    cooldown_until: nowIso(240_000),
    remaining_seconds: 240,
    last_failure_reason: 'HTTP 429 rate limited by target API',
    last_reporter_ip: '192.168.10.42',
    last_reported_at: nowIso(-60_000),
  },
];

const demoAuditLogs: AuditLogRow[] = [
  {
    id: 'aud-1',
    actor: 'demo-admin',
    request_id: 'req-9f12a8',
    action: 'SUBSCRIPTION_SYNC',
    target_type: 'subscription',
    target_id: 'sub-apac-feed',
    result: 'success',
    summary_redacted: 'Synced APAC Multi-Protocol Feed (apply): 14 source, 1 incompatible quarantined',
    created_at: nowIso(-7 * 60_000),
  },
  {
    id: 'aud-2',
    actor: 'demo-admin',
    request_id: 'req-8c41b2',
    action: 'SUBSCRIPTION_UPDATE',
    target_type: 'subscription',
    target_id: 'sub-us-res',
    result: 'success',
    summary_redacted: 'Updated static_list US Residential Pool (18 entries)',
    created_at: nowIso(-18 * 60_000),
  },
  {
    id: 'aud-3',
    actor: 'demo-admin',
    request_id: 'req-7a20d9',
    action: 'GROUP_CREATE',
    target_type: 'group',
    target_id: 'grp-apac-sticky',
    result: 'success',
    summary_redacted: 'Created proxy group APAC Sticky on dedicated Mixed port :30004',
    created_at: nowIso(-4 * 86400_000),
  },
  {
    id: 'aud-4',
    actor: 'demo-admin',
    request_id: 'req-6b19f0',
    action: 'PORT_CREDENTIALS_REVEAL',
    target_type: 'port',
    target_id: '20001',
    result: 'success',
    summary_redacted: 'Revealed Mixed proxy connection info for port 20001',
    created_at: nowIso(-95 * 60_000),
  },
];

const TARGET_HOSTS = [
  { host: 'api.github.com', ip: '140.82.121.6', port: 443 },
  { host: 'api.openai.com', ip: '104.18.7.192', port: 443 },
  { host: 'registry.npmjs.org', ip: '104.16.25.34', port: 443 },
  { host: 'pypi.org', ip: '151.101.0.223', port: 443 },
  { host: 'api.stripe.com', ip: '54.187.205.235', port: 443 },
  { host: 's3.us-east-1.amazonaws.com', ip: '52.217.164.8', port: 443 },
  { host: 'hub.docker.com', ip: '54.236.113.205', port: 443 },
  { host: 'cloudflare.com', ip: '104.16.132.229', port: 443 },
  { host: 'httpbin.org', ip: '34.231.119.44', port: 443 },
  { host: 'dns.google', ip: '8.8.8.8', port: 53 },
];

const CLIENT_IPS = ['192.168.10.42', '192.168.10.88', '10.0.4.15', '127.0.0.1'];

// Live connections mutated dynamically on every poll
let liveConns: ActiveConnectionDto[] = Array.from({ length: 12 }, (_, idx) => {
  const isGroup = idx % 3 === 0;
  const grp = demoGroups[idx % demoGroups.length];
  const activeNodes = demoNodes.filter((n) => n.status === 'ACTIVE');
  const node = activeNodes[(idx * 4) % activeNodes.length];
  const target = TARGET_HOSTS[idx % TARGET_HOSTS.length];
  const isUdp = target.port === 53;
  return {
    id: `live-conn-${idx + 1}`,
    started_at: nowIso(-(idx * 18_000 + 9_000)),
    duration_ms: idx * 18_000 + 9_000,
    source_ip: CLIENT_IPS[idx % CLIENT_IPS.length],
    source_port: 51200 + idx * 37,
    inbound_port: isGroup ? grp.port : node.local_port ?? 20001,
    inbound_kind: isGroup ? 'group' : 'node',
    inbound_type: isUdp ? 'SOCKS5' : idx % 2 === 0 ? 'HTTP' : 'SOCKS5',
    network: isUdp ? 'udp' : 'tcp',
    target_host: target.host,
    target_ip: target.ip,
    target_port: target.port,
    group_name: isGroup ? grp.name : null,
    node_mihomo_name: node.mihomo_name,
    node_display_name: node.display_name,
    subscription_name: node.subscription_name,
    chains: isGroup ? [node.mihomo_name, grp.mihomo_name] : [node.mihomo_name],
    upload_bytes: 18_400 + idx * 42_100,
    download_bytes: 145_000 + idx * 312_000,
    upload_speed_bps: 4_200 + idx * 1_900,
    download_speed_bps: 38_000 + idx * 24_500,
  };
});

// 120 historical connection logs
let demoHistoryLogs: ConnectionLogDto[] = Array.from({ length: 120 }, (_, i) => {
  const id = 1200 - i;
  const closedAgoMs = (i + 1) * 4 * 60_000 + ((i * 13_700) % 180_000);
  const durationMs = 240 + ((i * 1987) % 145_000);
  const isGroup = i % 3 !== 0;
  const grp = demoGroups[i % demoGroups.length];
  const activeNodes = demoNodes.filter((n) => n.status === 'ACTIVE');
  const node = activeNodes[(i * 3) % activeNodes.length];
  const target = TARGET_HOSTS[i % TARGET_HOSTS.length];
  const isUdp = target.port === 53 || i % 17 === 0;
  return {
    id,
    conn_id: `hist-${String(id).padStart(5, '0')}-a9f${(i % 9) + 1}`,
    started_at: nowIso(-(closedAgoMs + durationMs)),
    closed_at: nowIso(-closedAgoMs),
    duration_ms: durationMs,
    source_ip: CLIENT_IPS[i % CLIENT_IPS.length],
    source_port: 44000 + ((i * 173) % 18000),
    inbound_port: isGroup ? grp.port : node.local_port ?? 20001,
    inbound_kind: isGroup ? 'group' : 'node',
    inbound_type: isUdp ? 'SOCKS5' : i % 2 === 0 ? 'HTTP' : 'SOCKS5',
    network: isUdp ? 'udp' : 'tcp',
    target_host: target.host,
    target_ip: target.ip,
    target_port: target.port,
    group_name: isGroup ? grp.name : null,
    node_mihomo_name: node.mihomo_name,
    node_display_name: node.display_name,
    subscription_name: node.subscription_name,
    chains: isGroup ? [node.mihomo_name, grp.mihomo_name] : [node.mihomo_name],
    upload_bytes: 2_800 + ((i * 9_431) % 380_000),
    download_bytes: 18_000 + ((i * 87_123) % 4_800_000),
  };
});

const demoHealthChecks: NodeHealthCheckRow[] = demoNodes
  .filter((n) => n.status === 'ACTIVE')
  .slice(0, 30)
  .map((n, idx) => ({
    id: `hc-${idx + 1}`,
    node_id: n.id,
    checked_at: n.latest_checked_at ?? nowIso(-idx * 60_000),
    listener_status: 'listener_up',
    proxy_status: 'proxy_connectivity_ok',
    http_ok: true,
    socks5_ok: true,
    udp_ok: n.udp_ok,
    latency_ms: n.latest_latency_ms,
    test_target: 'http://cp.cloudflare.com/generate_204',
    egress_ip: n.latest_egress_ip,
    egress_country_code: n.region_code,
    egress_region: n.region_name,
    error_code: null,
    error_message_redacted: null,
  }));

function parseStaticListLocal(
  content: string,
  defaultProtocol: 'http' | 'socks5' = 'http'
): StaticParsePreviewResp {
  const lines = content.split(/\r?\n/);
  const invalid_lines: Array<{ line: number; reason: string }> = [];
  const protocols: Record<string, number> = {};
  const preview: StaticParsePreviewResp['preview'] = [];

  lines.forEach((rawLine, index) => {
    const lineNo = index + 1;
    const trimmed = rawLine.trim();
    if (!trimmed || trimmed.startsWith('#') || trimmed.startsWith('//')) return;

    let body = trimmed;
    let remark = '';
    const pipeIdx = body.indexOf('|');
    if (pipeIdx > 0) {
      remark = body.slice(pipeIdx + 1).trim();
      body = body.slice(0, pipeIdx).trim();
    } else {
      const hashIdx = body.indexOf('#');
      if (hashIdx > 0) {
        remark = body.slice(hashIdx + 1).trim();
        body = body.slice(0, hashIdx).trim();
      }
    }

    let protocol: string = defaultProtocol;
    let server = '';
    let port = 0;
    let hasAuth = false;

    const schemeMatch = body.match(/^(https?|socks5h?|socks):\/\/(.+)$/i);
    if (schemeMatch) {
      const rawScheme = schemeMatch[1].toLowerCase();
      protocol = rawScheme.startsWith('socks') ? 'socks5' : 'http';
      const rest = schemeMatch[2].replace(/\/.*$/, '');
      const atIdx = rest.lastIndexOf('@');
      const hostPort = atIdx >= 0 ? rest.slice(atIdx + 1) : rest;
      if (atIdx >= 0) hasAuth = true;
      const lastColon = hostPort.lastIndexOf(':');
      if (lastColon <= 0) {
        invalid_lines.push({ line: lineNo, reason: 'Missing port in URI' });
        return;
      }
      server = hostPort.slice(0, lastColon).replace(/^\[|\]$/g, '');
      port = Number(hostPort.slice(lastColon + 1));
    } else if (body.includes('@')) {
      const atIdx = body.lastIndexOf('@');
      hasAuth = true;
      const hostPort = body.slice(atIdx + 1);
      const lastColon = hostPort.lastIndexOf(':');
      if (lastColon <= 0) {
        invalid_lines.push({ line: lineNo, reason: 'Invalid user:pass@host:port format' });
        return;
      }
      server = hostPort.slice(0, lastColon).replace(/^\[|\]$/g, '');
      port = Number(hostPort.slice(lastColon + 1));
    } else {
      const parts = body.split(':');
      if (parts.length === 2) {
        server = parts[0];
        port = Number(parts[1]);
      } else if (parts.length >= 4) {
        server = parts[0];
        port = Number(parts[1]);
        hasAuth = true;
      } else {
        invalid_lines.push({ line: lineNo, reason: 'Unrecognized proxy entry format' });
        return;
      }
    }

    if (!server || !Number.isInteger(port) || port < 1 || port > 65535) {
      invalid_lines.push({ line: lineNo, reason: 'Invalid host or port (1–65535)' });
      return;
    }

    protocols[protocol] = (protocols[protocol] ?? 0) + 1;
    preview.push({
      name: remark || `${protocol}-${server}:${port}`,
      protocol,
      server,
      port,
      has_auth: hasAuth,
    });
  });

  return {
    valid_count: preview.length,
    invalid_lines,
    protocols,
    preview: preview.slice(0, 20),
  };
}

function buildPortsList(): PortDto[] {
  const nodePorts: PortDto[] = demoNodes
    .filter((n) => n.local_port !== null)
    .map((n) => ({
      port: n.local_port!,
      status: n.port_status || 'allocated',
      port_kind: 'node',
      listen_ip: demoSettings.listen_ip,
      lan_ip: demoSettings.lan_ip,
      local_http_proxy: `http://127.0.0.1:${n.local_port}`,
      local_socks5_proxy: `socks5://127.0.0.1:${n.local_port}`,
      lan_http_proxy: `http://${demoSettings.lan_ip}:${n.local_port}`,
      lan_socks5_proxy: `socks5://${demoSettings.lan_ip}:${n.local_port}`,
      auth_enabled: demoSettings.proxy_auth_enabled,
      node_id: n.id,
      node_display_name: n.display_name,
      node_mihomo_name: n.mihomo_name,
      node_protocol: n.protocol,
      node_status: n.status,
      node_enabled: n.enabled,
      group_id: null,
      group_name: null,
      group_type: null,
      subscription_id: n.subscription_id,
      subscription_name: n.subscription_name,
      region_code: n.region_code,
      region_name: n.region_name,
      region_source: n.region_source,
      latest_listener_status: n.latest_listener_status,
      latest_proxy_status: n.latest_proxy_status,
      latest_latency_ms: n.latest_latency_ms,
      latest_egress_ip: n.latest_egress_ip,
      udp_configured: n.udp_configured,
      udp_ok: n.udp_ok,
      udp_checked_at: n.udp_checked_at,
      allocated_at: n.created_at,
      reserved_until: n.port_status === 'reserved' ? nowIso(36 * 3600_000) : null,
      released_at: null,
    }));

  const groupPorts: PortDto[] = demoGroups.map((g) => ({
    port: g.port,
    status: 'allocated',
    port_kind: 'group',
    listen_ip: demoSettings.listen_ip,
    lan_ip: demoSettings.lan_ip,
    local_http_proxy: `http://127.0.0.1:${g.port}`,
    local_socks5_proxy: `socks5://127.0.0.1:${g.port}`,
    lan_http_proxy: `http://${demoSettings.lan_ip}:${g.port}`,
    lan_socks5_proxy: `socks5://${demoSettings.lan_ip}:${g.port}`,
    auth_enabled: demoSettings.proxy_auth_enabled,
    node_id: null,
    node_display_name: null,
    node_mihomo_name: null,
    node_protocol: null,
    node_status: null,
    node_enabled: null,
    group_id: g.id,
    group_name: g.name,
    group_type: g.group_type,
    subscription_id: null,
    subscription_name: null,
    region_code: g.filter.regions[0] ?? null,
    region_name: g.filter.regions.length > 0 ? g.filter.regions.join(', ') : 'Global',
    region_source: null,
    latest_listener_status: 'listener_up',
    latest_proxy_status: 'proxy_connectivity_ok',
    latest_latency_ms: 38,
    latest_egress_ip: null,
    udp_configured: true,
    udp_ok: true,
    udp_checked_at: nowIso(-600_000),
    allocated_at: g.created_at,
    reserved_until: null,
    released_at: null,
  }));

  return [...nodePorts, ...groupPorts].sort((a, b) => a.port - b.port);
}

function paginate<T>(items: T[], page = 1, pageSize = 20): PaginatedResponse<T> {
  const start = (page - 1) * pageSize;
  return {
    items: items.slice(start, start + pageSize),
    total: items.length,
    page,
    page_size: pageSize,
  };
}

function filterHistory(params: {
  from?: string;
  to?: string;
  inbound_port?: number;
  inbound_kind?: string;
  source_ip?: string;
  network?: string;
  search?: string;
}): ConnectionLogDto[] {
  const fromTs = params.from ? Date.parse(params.from) : null;
  const toTs = params.to ? Date.parse(params.to) : null;
  const kw = params.search?.trim().toLowerCase() || '';
  return demoHistoryLogs.filter((row) => {
    const ts = Date.parse(row.closed_at);
    if (fromTs && ts < fromTs) return false;
    if (toTs && ts > toTs) return false;
    if (params.inbound_port && row.inbound_port !== params.inbound_port) return false;
    if (params.inbound_kind && row.inbound_kind !== params.inbound_kind) return false;
    if (params.source_ip && !row.source_ip.includes(params.source_ip)) return false;
    if (params.network && row.network.toLowerCase() !== params.network.toLowerCase()) return false;
    if (kw) {
      const hay = `${row.target_host} ${row.target_ip} ${row.node_display_name} ${row.group_name ?? ''} ${row.source_ip}`.toLowerCase();
      if (!hay.includes(kw)) return false;
    }
    return true;
  });
}

export const demoApi: ApiClient = {
  // Auth & Setup
  getSetupStatus: async () => ({
    needs_setup: false,
    version: '1.0.0-demo',
    public_host: demoSettings.lan_ip,
    brand: 'Porvel',
  }),
  completeSetup: async (username) => ({
    username: username || 'demo-admin',
    csrf_token: 'demo-csrf-token',
  }),
  login: async (username) => ({
    username: username || 'demo-admin',
    csrf_token: 'demo-csrf-token',
    bearer_token: 'demo-bearer-token',
  }),
  logout: async () => ({ logged_out: true }),
  me: async () => ({
    authenticated: true,
    username: 'demo-admin',
    csrf_token: 'demo-csrf-token',
  }),
  changePassword: async () => {
    await delay();
    return { changed: true };
  },
  rotateProxyCredentials: async () => {
    await delay(250);
    revisionCounter += 1;
    demoProxyUser = `pv_${Math.random().toString(36).slice(2, 10)}`;
    demoProxyPass = `Pv${Math.random().toString(36).slice(2, 14)}`;
    return { rotated: true, revision: revisionCounter };
  },

  // Upstreams
  listSubscriptions: async (params = {}) => {
    await delay(80);
    const active = demoSubscriptions.filter((s) => params.include_deleted || !s.deleted_at);
    return paginate(active, params.page ?? 1, params.page_size ?? 20);
  },
  createSubscription: async (body) => {
    await delay(200);
    const id = `sub-custom-${Date.now()}`;
    const shortCode = body.name
      .replace(/[^A-Za-z0-9]/g, '')
      .slice(0, 4)
      .toUpperCase() || 'UPST';
    const isStatic = body.source_type === 'static_list';
    const parsed = isStatic
      ? parseStaticListLocal(body.sub_store_ref, body.static_default_protocol || 'http')
      : null;
    const count = parsed ? parsed.valid_count : 4;
    const row: SubscriptionDto = {
      id,
      short_code: shortCode,
      name: body.name,
      source_type: body.source_type || 'direct_yaml',
      sub_store_ref_redacted: isStatic
        ? `static_list (${count} entries)`
        : body.sub_store_ref.replace(/(token|key|pass)=[^&]+/gi, '$1=***'),
      output_format: body.output_format || 'mihomo',
      static_default_protocol: body.static_default_protocol || 'http',
      static_line_count: count,
      enabled: body.enabled ?? true,
      sync_interval_minutes: body.sync_interval_minutes ?? 360,
      last_attempt_at: null,
      last_success_at: null,
      last_error_code: null,
      last_error_message: null,
      last_node_count: 0,
      active_node_count: 0,
      allocated_port_count: 0,
      created_at: nowIso(),
      updated_at: nowIso(),
      deleted_at: null,
    };
    demoSubscriptions.unshift(row);
    return row;
  },
  updateSubscription: async (id, body) => {
    await delay(150);
    const target = demoSubscriptions.find((s) => s.id === id);
    if (!target) throw new Error('Upstream not found');
    Object.assign(target, {
      ...(body.name !== undefined ? { name: body.name } : {}),
      ...(body.source_type !== undefined ? { source_type: body.source_type } : {}),
      ...(body.static_default_protocol !== undefined
        ? { static_default_protocol: body.static_default_protocol }
        : {}),
      ...(body.enabled !== undefined ? { enabled: body.enabled } : {}),
      ...(body.sync_interval_minutes !== undefined
        ? { sync_interval_minutes: body.sync_interval_minutes }
        : {}),
      updated_at: nowIso(),
    });
    if (body.sub_store_ref && target.source_type === 'static_list') {
      const parsed = parseStaticListLocal(
        body.sub_store_ref,
        (target.static_default_protocol as 'http' | 'socks5') || 'http'
      );
      target.static_line_count = parsed.valid_count;
      target.sub_store_ref_redacted = `static_list (${parsed.valid_count} entries)`;
    }
    return { ...target };
  },
  deleteSubscription: async (id) => {
    await delay(150);
    const target = demoSubscriptions.find((s) => s.id === id);
    if (target) target.deleted_at = nowIso();
    return { deleted: true, id };
  },
  testSubscription: async (id) => {
    await delay(300);
    const sub = demoSubscriptions.find((s) => s.id === id);
    const subNodes = demoNodes.filter((n) => n.subscription_id === id);
    const protocols: Record<string, number> = {};
    subNodes.forEach((n) => {
      protocols[n.protocol] = (protocols[n.protocol] ?? 0) + 1;
    });
    const result: FetchTestResult = {
      ok: true,
      resolved_url_redacted: sub?.sub_store_ref_redacted || 'static_list',
      http_status: sub?.source_type === 'static_list' ? null : 200,
      content_type: sub?.source_type === 'static_list' ? 'text/plain' : 'application/yaml',
      byte_size: 2048 + subNodes.length * 160,
      proxy_count: subNodes.length || 4,
      protocols: Object.keys(protocols).length > 0 ? protocols : { http: 2, socks5: 2 },
      error_code: null,
      error_message: null,
    };
    return result;
  },
  parseStaticPreview: async (content, defaultProtocol = 'http') => {
    await delay(90);
    return parseStaticListLocal(content, defaultProtocol);
  },
  syncSubscription: async (id, mode) => {
    await delay(200);
    const sub = demoSubscriptions.find((s) => s.id === id);
    const runId = `run-demo-${Date.now()}`;
    const count = sub?.active_node_count || sub?.static_line_count || 4;
    if (sub) {
      sub.last_attempt_at = nowIso();
      sub.last_success_at = nowIso();
      if (sub.active_node_count === 0) {
        sub.active_node_count = count;
        sub.allocated_port_count = count;
        sub.last_node_count = count;
      }
    }
    demoSyncRuns.unshift({
      id: runId,
      subscription_id: id,
      subscription_name: sub?.name || 'Custom Upstream',
      trigger_type: 'manual',
      mode,
      started_at: nowIso(-800),
      finished_at: nowIso(),
      status: 'succeeded',
      source_node_count: count,
      added_count: 0,
      modified_count: 1,
      renamed_count: 0,
      missing_count: 0,
      recovered_count: 0,
      deleted_count: 0,
      incompatible_count: 0,
      ambiguous_count: 0,
      error_code: null,
      error_message_redacted: null,
      diff_summary_json: JSON.stringify({ simulated: true, mode, modified: 1 }),
      config_revision_id: mode === 'apply' ? `rev-${++revisionCounter}` : null,
    });
    return { sync_run_id: runId, mode, status: 'succeeded' };
  },

  // Nodes
  listNodes: async (params = {}) => {
    await delay(90);
    const kw = params.search?.trim().toLowerCase() || '';
    let filtered = demoNodes.filter((n) => {
      if (params.subscription_id && n.subscription_id !== params.subscription_id) return false;
      if (params.protocol && n.protocol !== params.protocol) return false;
      if (params.region && n.region_code !== params.region) return false;
      if (params.status && n.status !== params.status) return false;
      if (params.enabled !== undefined && n.enabled !== params.enabled) return false;
      if (params.udp === 'supported' && n.udp_ok !== true) return false;
      if (params.udp === 'unsupported' && n.udp_ok !== false) return false;
      if (params.udp === 'untested' && n.udp_ok !== null) return false;
      if (kw) {
        const hay = `${n.display_name} ${n.server} ${n.latest_egress_ip ?? ''} ${n.local_port ?? ''} ${n.subscription_name}`.toLowerCase();
        if (!hay.includes(kw)) return false;
      }
      return true;
    });

    const sort = params.sort || 'port_asc';
    filtered = [...filtered].sort((a, b) => {
      if (sort === 'port_desc') return (b.local_port ?? 0) - (a.local_port ?? 0);
      if (sort === 'name_asc') return a.display_name.localeCompare(b.display_name);
      if (sort === 'protocol_asc') return a.protocol.localeCompare(b.protocol);
      if (sort === 'updated_desc') return b.updated_at.localeCompare(a.updated_at);
      return (a.local_port ?? 99999) - (b.local_port ?? 99999);
    });

    return paginate(filtered, params.page ?? 1, params.page_size ?? 30);
  },
  listNodeRegions: async (subscription_id) => {
    const map = new Map<string, RegionOptionDto>();
    demoNodes
      .filter((n) => !subscription_id || n.subscription_id === subscription_id)
      .forEach((n) => {
        if (!n.region_code) return;
        const prev = map.get(n.region_code);
        if (prev) prev.count += 1;
        else map.set(n.region_code, { code: n.region_code, name: n.region_name || n.region_code, count: 1 });
      });
    return Array.from(map.values()).sort((a, b) => b.count - a.count);
  },
  getNode: async (id) => {
    const found = demoNodes.find((n) => n.id === id);
    if (!found) throw new Error('Endpoint not found');
    return { ...found };
  },
  patchNode: async (id, body) => {
    await delay(120);
    const found = demoNodes.find((n) => n.id === id);
    if (!found) throw new Error('Endpoint not found');
    if (body.enabled !== undefined) found.enabled = body.enabled;
    if (body.display_name !== undefined) found.display_name = body.display_name;
    if (body.resolve_status) found.status = body.resolve_status;
    found.updated_at = nowIso();
    return { ...found };
  },
  batchUpdateNodes: async (nodeIds, enabled) => {
    await delay(160);
    const set = new Set(nodeIds);
    let updated = 0;
    demoNodes.forEach((n) => {
      if (set.has(n.id)) {
        n.enabled = enabled;
        updated += 1;
      }
    });
    return { updated_count: updated };
  },
  healthCheckNode: async (id) => {
    await delay(320);
    const n = demoNodes.find((x) => x.id === id);
    if (!n) throw new Error('Endpoint not found');
    const latency = Math.max(18, (n.latest_latency_ms ?? 55) + Math.floor(Math.random() * 14 - 7));
    n.latest_latency_ms = latency;
    n.latest_checked_at = nowIso();
    n.latest_proxy_status = 'proxy_connectivity_ok';
    n.latest_listener_status = 'listener_up';
    const row: NodeHealthCheckRow = {
      id: `hc-${Date.now()}`,
      node_id: n.id,
      checked_at: n.latest_checked_at,
      listener_status: 'listener_up',
      proxy_status: 'proxy_connectivity_ok',
      http_ok: true,
      socks5_ok: true,
      udp_ok: n.udp_configured ? true : false,
      latency_ms: latency,
      test_target: demoSettings.health_check_target,
      egress_ip: n.latest_egress_ip,
      egress_country_code: n.region_code,
      egress_region: n.region_name,
      error_code: null,
      error_message_redacted: null,
    };
    demoHealthChecks.unshift(row);
    return row;
  },
  getNodeHistory: async (id) => [
    {
      id: `hist-${id}-1`,
      node_id: id,
      sync_run_id: 'run-demo-005',
      event_type: 'CREATED',
      old_status: null,
      new_status: 'ACTIVE',
      old_display_name: null,
      new_display_name: null,
      old_fingerprint: null,
      new_fingerprint: null,
      details_redacted: 'Imported and assigned dedicated Mixed port',
      created_at: nowIso(-10 * 86400_000),
    },
  ],

  // Ports
  listPorts: async (params = {}) => {
    await delay(90);
    const kw = params.search?.trim().toLowerCase() || '';
    const filtered = buildPortsList().filter((p) => {
      if (params.subscription_id && p.subscription_id !== params.subscription_id) return false;
      if (params.status && p.status !== params.status) return false;
      if (params.udp === 'supported' && p.udp_ok !== true) return false;
      if (params.udp === 'unsupported' && p.udp_ok !== false) return false;
      if (params.udp === 'untested' && p.udp_ok !== null) return false;
      if (kw) {
        const hay = `${p.port} ${p.node_display_name ?? ''} ${p.group_name ?? ''} ${p.latest_egress_ip ?? ''} ${p.subscription_name ?? ''}`.toLowerCase();
        if (!hay.includes(kw)) return false;
      }
      return true;
    });
    return paginate(filtered, params.page ?? 1, params.page_size ?? 30);
  },
  testPort: async (port) => {
    await delay(300);
    const match = buildPortsList().find((p) => p.port === port);
    const latency = (match?.latest_latency_ms ?? 42) + Math.floor(Math.random() * 10 - 5);
    return {
      port,
      listener_up: true,
      proxy_connectivity_ok: true,
      http_ok: true,
      socks5_ok: true,
      udp_ok: match?.udp_ok ?? true,
      latency_ms: Math.max(15, latency),
      egress_ip: match?.latest_egress_ip ?? '198.51.100.24',
      egress_country_code: match?.region_code ?? 'US',
      egress_region: match?.region_name ?? 'United States',
      error_message: null,
    };
  },
  batchTestPorts: async () => {
    await delay(350);
    const total = buildPortsList().filter((p) => p.status === 'allocated').length;
    return { total, up_count: total, down_count: 0 };
  },
  reassignPort: async (port, new_port) => {
    await delay(180);
    const node = demoNodes.find((n) => n.local_port === port);
    if (!node) throw new Error('Port not found');
    node.local_port = new_port;
    const updated = buildPortsList().find((p) => p.port === new_port)!;
    return updated;
  },
  revealPortCredentials: async (port) => {
    await delay(100);
    const authPart = demoSettings.proxy_auth_enabled ? `${demoProxyUser}:${demoProxyPass}@` : '';
    const localHttp = `http://${authPart}127.0.0.1:${port}`;
    const localSocks = `socks5h://${authPart}127.0.0.1:${port}`;
    const lanHttp = `http://${authPart}${demoSettings.lan_ip}:${port}`;
    const lanSocks = `socks5h://${authPart}${demoSettings.lan_ip}:${port}`;
    const dto: PortCredentialsDto = {
      port,
      listen_ip: demoSettings.listen_ip,
      auth_enabled: demoSettings.proxy_auth_enabled,
      username: demoProxyUser,
      password: demoProxyPass,
      local_http_url: localHttp,
      local_socks5_url: localSocks,
      lan_http_url: lanHttp,
      lan_socks5_url: lanSocks,
      curl_http_example: `curl -x "${localHttp}" https://api.ipify.org?format=json`,
      curl_socks5_example: `curl -x "${localSocks}" https://api.ipify.org?format=json`,
    };
    return dto;
  },

  // Sync
  syncAll: async (mode) => {
    await delay(200);
    const runId = `run-all-${Date.now()}`;
    demoSyncRuns.unshift({
      id: runId,
      subscription_id: null,
      subscription_name: null,
      trigger_type: 'manual',
      mode,
      started_at: nowIso(-900),
      finished_at: nowIso(),
      status: 'succeeded',
      source_node_count: demoNodes.length,
      added_count: 0,
      modified_count: 2,
      renamed_count: 0,
      missing_count: 1,
      recovered_count: 0,
      deleted_count: 0,
      incompatible_count: 1,
      ambiguous_count: 0,
      error_code: null,
      error_message_redacted: null,
      diff_summary_json: JSON.stringify({ simulated: true, mode }),
      config_revision_id: mode === 'apply' ? `rev-${++revisionCounter}` : null,
    });
    return { sync_run_id: runId, mode, status: 'succeeded' };
  },
  listSyncRuns: async (params = {}) => {
    await delay(80);
    const filtered = params.subscription_id
      ? demoSyncRuns.filter((r) => r.subscription_id === params.subscription_id)
      : demoSyncRuns;
    return paginate(filtered, params.page ?? 1, params.page_size ?? 20);
  },
  getSyncRun: async (id) => {
    const found = demoSyncRuns.find((r) => r.id === id) ?? demoSyncRuns[0];
    return { ...found };
  },

  // Health
  getHealthSummary: async () => {
    const active = demoNodes.filter((n) => n.status === 'ACTIVE' && n.enabled);
    const latencies = active
      .map((n) => n.latest_latency_ms)
      .filter((v): v is number => v !== null);
    const avg = latencies.length
      ? Math.round(latencies.reduce((a, b) => a + b, 0) / latencies.length)
      : 54;
    return {
      total_nodes: demoNodes.length,
      active_runnable_nodes: active.length,
      latest_listener_up: active.length,
      latest_proxy_ok: active.length,
      latest_proxy_failed: 0,
      udp_ok_count: active.filter((n) => n.udp_ok === true).length,
      udp_failed_count: active.filter((n) => n.udp_ok === false).length,
      avg_latency_ms: avg,
    };
  },
  batchHealthCheck: async (body) => {
    await delay(380);
    const targets = demoNodes
      .filter(
        (n) =>
          n.status === 'ACTIVE' &&
          n.enabled &&
          (!body.subscription_id || n.subscription_id === body.subscription_id) &&
          (!body.node_ids || body.node_ids.includes(n.id))
      )
      .slice(0, body.limit ?? 50);
    const results: NodeHealthCheckRow[] = targets.map((n) => ({
      id: `hc-batch-${n.id}-${Date.now()}`,
      node_id: n.id,
      checked_at: nowIso(),
      listener_status: 'listener_up',
      proxy_status: 'proxy_connectivity_ok',
      http_ok: true,
      socks5_ok: true,
      udp_ok: n.udp_ok,
      latency_ms: n.latest_latency_ms ?? 52,
      test_target: demoSettings.health_check_target,
      egress_ip: n.latest_egress_ip,
      egress_country_code: n.region_code,
      egress_region: n.region_name,
      error_code: null,
      error_message_redacted: null,
    }));
    demoHealthChecks.unshift(...results.slice(0, 10));
    return {
      checked: results.length,
      proxy_ok_count: results.length,
      proxy_failed_count: 0,
      udp_ok_count: results.filter((r) => r.udp_ok === true).length,
      results,
    };
  },
  batchUdpCheck: async (body) => {
    await delay(320);
    const targets = demoNodes
      .filter(
        (n) =>
          n.status === 'ACTIVE' &&
          n.enabled &&
          (!body.subscription_id || n.subscription_id === body.subscription_id) &&
          (!body.node_ids || body.node_ids.includes(n.id)) &&
          (!body.only_untested || n.udp_ok === null)
      )
      .slice(0, body.limit ?? 300);
    let ok = 0;
    let fail = 0;
    const results = targets.map((n) => {
      const udpOk = n.udp_configured;
      n.udp_ok = udpOk;
      n.udp_checked_at = nowIso();
      if (udpOk) ok += 1;
      else fail += 1;
      return {
        node_id: n.id,
        port: n.local_port,
        listener_up: true,
        udp_ok: udpOk,
        checked_at: n.udp_checked_at,
        error_message: null,
      };
    });
    return { checked: results.length, udp_ok_count: ok, udp_failed_count: fail, skipped_count: 0, results };
  },
  listHealthChecks: async (limit = 100) => demoHealthChecks.slice(0, limit),

  // System
  getSystemStatus: async (): Promise<SystemStatus> => {
    const activeSubs = demoSubscriptions.filter((s) => !s.deleted_at);
    const activeNodes = demoNodes.filter((n) => n.status === 'ACTIVE');
    const missingNodes = demoNodes.filter((n) => n.status === 'MISSING');
    const incompatNodes = demoNodes.filter((n) => n.status === 'INCOMPATIBLE');
    const allocatedPorts = buildPortsList().filter((p) => p.status === 'allocated');
    return {
      api: { status: 'ok', bind_addr: '0.0.0.0:8765', version: '1.0.0-demo' },
      system_state: demoSettings.system_state,
      lan_ip: demoSettings.lan_ip,
      listen_ip: demoSettings.listen_ip,
      mihomo: {
        binary_path: '/usr/local/bin/mihomo',
        binary_exists: true,
        running: true,
        pid: 4812,
        controller_url: 'http://127.0.0.1:9090',
        controller_healthy: true,
        version: '1.19.2',
        active_listener_count: allocatedPorts.length,
        active_ports_sample: allocatedPorts.slice(0, 8).map((p) => p.port),
        current_config_exists: true,
      },
      sub_store: { base_url: demoSettings.sub_store_base_url, reachable: false },
      external_api: {
        enabled: demoSettings.external_api_enabled,
        bind_addr: '0.0.0.0:8766',
        cooldown_count: demoCooldowns.length,
        docs_url: 'https://github.com/skyfyl/porvel#external-proxy-pool-api',
        openapi_url: 'https://github.com/skyfyl/porvel',
      },
      counts: {
        subscriptions_total: activeSubs.length,
        subscriptions_enabled: activeSubs.filter((s) => s.enabled).length,
        nodes_active: activeNodes.length,
        nodes_missing: missingNodes.length,
        nodes_incompatible: incompatNodes.length,
        nodes_ambiguous: 0,
        ports_allocated: allocatedPorts.length,
        ports_reserved: demoNodes.filter((n) => n.port_status === 'reserved').length,
        ports_conflict: 0,
        port_pool_capacity: demoSettings.port_pool_end - demoSettings.port_pool_start + 1,
      },
    };
  },
  listConfigRevisions: async () => [...demoRevisions],
  rollbackConfigRevision: async (id) => {
    await delay(260);
    const target = demoRevisions.find((r) => r.id === id) ?? demoRevisions[0];
    revisionCounter += 1;
    const next: ConfigRevisionRow = {
      ...target,
      id: `rev-${revisionCounter}`,
      revision: revisionCounter,
      created_at: nowIso(),
      applied_at: nowIso(),
      status: 'applied',
      failure_reason: `Rolled back from #${target.revision}`,
    };
    demoRevisions.unshift(next);
    return next;
  },
  manualReload: async () => {
    await delay(240);
    return { reloaded: true };
  },
  getLogs: async (lines = 120) => {
    const sample = [
      `${nowIso(-120_000)} INFO  [porvel] Mihomo core v1.19.2 healthy · 50 Mixed listeners active`,
      `${nowIso(-95_000)} INFO  [mixed:30001] TCP 192.168.10.42:53812 -> api.github.com:443 via GRP_US_LOWEST_LATENCY -> USR_US-Virginia-01_20001`,
      `${nowIso(-72_000)} INFO  [mixed:30003] TCP 192.168.10.88:49210 -> api.openai.com:443 via GRP_GLOBAL_RR -> APAC_JP-Tokyo-02_20036`,
      `${nowIso(-54_000)} INFO  [health] Periodic probe completed: 46/46 active endpoints OK (avg 54ms)`,
      `${nowIso(-32_000)} INFO  [mixed:20019] TCP 10.0.4.15:60122 -> api.stripe.com:443 via EUD_GB-London-01_20019`,
      `${nowIso(-18_000)} INFO  [mixed:30004] UDP 192.168.10.42:58901 -> dns.google:53 via GRP_APAC_STICKY -> APAC_HK-Hong Kong-01_20045`,
      `${nowIso(-6_000)} INFO  [collector] Flushed 14 closed connections to SQLite (WAL mode)`,
    ];
    return { mihomo_lines: sample.slice(-lines) };
  },
  getAuditLogs: async () => [...demoAuditLogs],

  // Client Connection Logs
  getActiveConnections: async (params = {}) => {
    // Animate live speeds & cumulative traffic on each poll
    liveConns = liveConns.map((c, idx) => {
      const upSpeed = Math.max(800, Math.round(c.upload_speed_bps * (0.75 + Math.random() * 0.55) + idx * 120));
      const downSpeed = Math.max(4_000, Math.round(c.download_speed_bps * (0.7 + Math.random() * 0.65) + idx * 900));
      return {
        ...c,
        duration_ms: c.duration_ms + 1000,
        upload_speed_bps: upSpeed,
        download_speed_bps: downSpeed,
        upload_bytes: c.upload_bytes + upSpeed,
        download_bytes: c.download_bytes + downSpeed,
      };
    });

    const kw = params.search?.trim().toLowerCase() || '';
    const filtered = liveConns.filter((c) => {
      if (params.port && c.inbound_port !== params.port) return false;
      if (params.source_ip && !c.source_ip.includes(params.source_ip)) return false;
      if (kw) {
        const hay = `${c.target_host} ${c.target_ip} ${c.node_display_name} ${c.group_name ?? ''} ${c.source_ip}`.toLowerCase();
        if (!hay.includes(kw)) return false;
      }
      return true;
    });

    const resp: ActiveConnectionsResponse = {
      collected_at: nowIso(),
      collector_enabled: demoSettings.connection_log_enabled,
      mihomo_available: true,
      active_count: filtered.length,
      upload_speed_bps: filtered.reduce((acc, c) => acc + c.upload_speed_bps, 0),
      download_speed_bps: filtered.reduce((acc, c) => acc + c.download_speed_bps, 0),
      upload_total_bytes: 184_200_000 + filtered.reduce((acc, c) => acc + c.upload_bytes, 0),
      download_total_bytes: 2_480_000_000 + filtered.reduce((acc, c) => acc + c.download_bytes, 0),
      mihomo_memory_bytes: 38_400_000 + Math.floor(Math.random() * 1_200_000),
      dropped_log_count: 0,
      items: filtered,
    };
    return resp;
  },
  closeAllConnections: async () => {
    await delay(150);
    liveConns = [];
    return { closed: true, conn_id: null };
  },
  closeConnection: async (connId) => {
    await delay(100);
    liveConns = liveConns.filter((c) => c.id !== connId);
    return { closed: true, conn_id: connId };
  },
  listConnectionHistory: async (params = {}) => {
    await delay(90);
    let rows = filterHistory(params);
    const sort = params.sort || 'closed_at_desc';
    rows = [...rows].sort((a, b) => {
      if (sort === 'download_desc') return b.download_bytes - a.download_bytes;
      if (sort === 'upload_desc') return b.upload_bytes - a.upload_bytes;
      if (sort === 'duration_desc') return b.duration_ms - a.duration_ms;
      return b.closed_at.localeCompare(a.closed_at);
    });
    return paginate(rows, params.page ?? 1, params.page_size ?? 50);
  },
  getConnectionStats: async (params = {}) => {
    const rows = filterHistory(params);
    const sourceMap = new Map<string, { connections: number; up: number; down: number }>();
    const portMap = new Map<
      number,
      { kind: string; label: string; connections: number; up: number; down: number }
    >();
    let totalUp = 0;
    let totalDown = 0;
    rows.forEach((r) => {
      totalUp += r.upload_bytes;
      totalDown += r.download_bytes;
      const src = sourceMap.get(r.source_ip) ?? { connections: 0, up: 0, down: 0 };
      src.connections += 1;
      src.up += r.upload_bytes;
      src.down += r.download_bytes;
      sourceMap.set(r.source_ip, src);

      const p = portMap.get(r.inbound_port) ?? {
        kind: r.inbound_kind,
        label: r.group_name || r.node_display_name,
        connections: 0,
        up: 0,
        down: 0,
      };
      p.connections += 1;
      p.up += r.upload_bytes;
      p.down += r.download_bytes;
      portMap.set(r.inbound_port, p);
    });

    const stats: ConnectionStatsResponse = {
      total_connections: rows.length,
      total_upload_bytes: totalUp,
      total_download_bytes: totalDown,
      unique_source_ips: sourceMap.size,
      db_total_rows: demoHistoryLogs.length,
      db_file_size_bytes: 1_840_000,
      retention_days: demoSettings.connection_log_retention_days,
      max_rows: demoSettings.connection_log_max_rows,
      collector_enabled: demoSettings.connection_log_enabled,
      dropped_log_count: 0,
      top_sources: Array.from(sourceMap.entries())
        .map(([source_ip, v]) => ({
          source_ip,
          connections: v.connections,
          upload_bytes: v.up,
          download_bytes: v.down,
        }))
        .sort((a, b) => b.connections - a.connections)
        .slice(0, 5),
      top_ports: Array.from(portMap.entries())
        .map(([inbound_port, v]) => ({
          inbound_port,
          inbound_kind: v.kind,
          label: v.label,
          connections: v.connections,
          upload_bytes: v.up,
          download_bytes: v.down,
        }))
        .sort((a, b) => b.connections - a.connections)
        .slice(0, 5),
    };
    return stats;
  },
  clearConnectionHistory: async () => {
    await delay(150);
    const deleted = demoHistoryLogs.length;
    demoHistoryLogs = [];
    return { deleted_rows: deleted };
  },

  // Settings
  getSettings: async () => ({ ...demoSettings }),
  updateSettings: async (body) => {
    await delay(140);
    Object.assign(demoSettings, body);
    if (body.lan_ip === 'auto' || body.lan_ip === '') {
      demoSettings.lan_ip = '192.168.10.24';
    }
    return { ...demoSettings };
  },
  listExternalCooldowns: async () => [...demoCooldowns],
  clearExternalCooldown: async (port) => {
    await delay(120);
    if (port === 'all') {
      const count = demoCooldowns.length;
      demoCooldowns.length = 0;
      return { target: 'all', cleared_count: count };
    }
    const idx = demoCooldowns.findIndex((c) => c.port === port);
    if (idx >= 0) {
      demoCooldowns.splice(idx, 1);
      return { target: String(port), cleared_count: 1 };
    }
    return { target: String(port), cleared_count: 0 };
  },

  // Proxy Groups
  listGroups: async () => {
    await delay(80);
    return demoGroups.map(toProxyGroupDto);
  },
  getGroup: async (id) => {
    const g = demoGroups.find((x) => x.id === id);
    if (!g) throw new Error('Group not found');
    const members = matchNodesForFilter(
      g.filter,
      g.include_node_ids,
      g.exclude_node_ids,
      g.priority_node_ids
    ).map(toGroupMember);
    const detail: GroupDetailDto = {
      ...toProxyGroupDto(g),
      members,
      warnings: [],
    };
    return detail;
  },
  createGroup: async (body) => {
    await delay(180);
    const usedPorts = new Set(demoGroups.map((g) => g.port));
    let port = body.port ?? 30001;
    while (usedPorts.has(port)) port += 1;
    const g: InternalGroup = {
      id: `grp-${Date.now()}`,
      name: body.name,
      mihomo_name: `GRP_${body.name.toUpperCase().replace(/[^A-Z0-9]/g, '_').slice(0, 20)}`,
      group_type: body.group_type,
      enabled: body.enabled ?? true,
      description: body.description ?? null,
      filter: body.filter,
      include_node_ids: body.include_node_ids ?? [],
      exclude_node_ids: body.exclude_node_ids ?? [],
      priority_node_ids: body.priority_node_ids ?? [],
      test_url: body.test_url || 'http://cp.cloudflare.com/generate_204',
      expected_status: body.expected_status ?? '204',
      interval_secs: body.interval_secs ?? 300,
      timeout_ms: body.timeout_ms ?? 5000,
      tolerance_ms: body.tolerance_ms ?? 50,
      lazy: body.lazy ?? false,
      max_failed_times: body.max_failed_times ?? 3,
      lb_strategy: body.lb_strategy ?? null,
      port,
      created_at: nowIso(),
      updated_at: nowIso(),
    };
    demoGroups.push(g);
    revisionCounter += 1;
    return { group: toProxyGroupDto(g), config_revision: revisionCounter };
  },
  updateGroup: async (id, body) => {
    await delay(160);
    const g = demoGroups.find((x) => x.id === id);
    if (!g) throw new Error('Group not found');
    Object.assign(g, {
      ...(body.name !== undefined ? { name: body.name } : {}),
      ...(body.group_type !== undefined ? { group_type: body.group_type } : {}),
      ...(body.enabled !== undefined ? { enabled: body.enabled } : {}),
      ...(body.description !== undefined ? { description: body.description } : {}),
      ...(body.filter !== undefined ? { filter: body.filter } : {}),
      ...(body.include_node_ids !== undefined ? { include_node_ids: body.include_node_ids } : {}),
      ...(body.exclude_node_ids !== undefined ? { exclude_node_ids: body.exclude_node_ids } : {}),
      ...(body.priority_node_ids !== undefined ? { priority_node_ids: body.priority_node_ids } : {}),
      ...(body.test_url !== undefined && body.test_url ? { test_url: body.test_url } : {}),
      ...(body.expected_status !== undefined ? { expected_status: body.expected_status } : {}),
      ...(body.interval_secs !== undefined ? { interval_secs: body.interval_secs } : {}),
      ...(body.timeout_ms !== undefined ? { timeout_ms: body.timeout_ms } : {}),
      ...(body.tolerance_ms !== undefined ? { tolerance_ms: body.tolerance_ms } : {}),
      ...(body.lazy !== undefined ? { lazy: body.lazy } : {}),
      ...(body.max_failed_times !== undefined ? { max_failed_times: body.max_failed_times } : {}),
      ...(body.lb_strategy !== undefined ? { lb_strategy: body.lb_strategy } : {}),
      ...(body.port ? { port: body.port } : {}),
      updated_at: nowIso(),
    });
    revisionCounter += 1;
    return { group: toProxyGroupDto(g), config_revision: revisionCounter };
  },
  deleteGroup: async (id) => {
    await delay(150);
    const idx = demoGroups.findIndex((g) => g.id === id);
    const released = idx >= 0 ? demoGroups[idx].port : null;
    if (idx >= 0) demoGroups.splice(idx, 1);
    revisionCounter += 1;
    return { deleted: true, id, released_port: released, config_revision: revisionCounter };
  },
  previewGroup: async (body) => {
    await delay(80);
    const matched = matchNodesForFilter(
      body.filter,
      body.include_node_ids,
      body.exclude_node_ids,
      body.priority_node_ids
    ).map(toGroupMember);
    const resp: PreviewGroupResp = {
      member_count: matched.length,
      is_empty: matched.length === 0,
      members: matched,
      warnings: [],
    };
    return resp;
  },
  getGroupRuntime: async (id) => {
    const g = demoGroups.find((x) => x.id === id);
    if (!g) throw new Error('Group not found');
    const matched = matchNodesForFilter(
      g.filter,
      g.include_node_ids,
      g.exclude_node_ids,
      g.priority_node_ids
    );
    const sorted = [...matched].sort(
      (a, b) => (a.latest_latency_ms ?? 999) - (b.latest_latency_ms ?? 999)
    );
    const current = g.group_type === 'load-balance' ? null : g.group_type === 'url-test' ? sorted[0] : matched[0];
    const rt: GroupRuntimeDto = {
      group_id: g.id,
      mihomo_name: g.mihomo_name,
      mihomo_available: true,
      now: current?.mihomo_name ?? null,
      now_display_name: current?.display_name ?? null,
      now_delay_ms: current?.latest_latency_ms ?? null,
      all_failed: false,
      members: matched.map((n) => ({
        node_id: n.id,
        mihomo_name: n.mihomo_name,
        display_name: n.display_name,
        subscription_name: n.subscription_name,
        alive: true,
        last_delay_ms: n.latest_latency_ms,
        last_tested_at: n.latest_checked_at,
        is_current: current?.id === n.id,
        udp_configured: n.udp_configured,
        udp_ok: n.udp_ok,
      })),
    };
    return rt;
  },
  delayTestGroup: async (id) => {
    await delay(320);
    const g = demoGroups.find((x) => x.id === id);
    if (!g) throw new Error('Group not found');
    const matched = matchNodesForFilter(
      g.filter,
      g.include_node_ids,
      g.exclude_node_ids,
      g.priority_node_ids
    );
    matched.forEach((n) => {
      n.latest_latency_ms = Math.max(16, (n.latest_latency_ms ?? 55) + Math.floor(Math.random() * 12 - 6));
    });
    const best = [...matched].sort((a, b) => (a.latest_latency_ms ?? 999) - (b.latest_latency_ms ?? 999))[0];
    const resp: GroupDelayTestResp = {
      group_id: g.id,
      mihomo_name: g.mihomo_name,
      test_url: g.test_url,
      timeout_ms: g.timeout_ms,
      tested_count: matched.length,
      alive_count: matched.length,
      now: g.group_type === 'load-balance' ? null : best?.mihomo_name ?? null,
      now_display_name: g.group_type === 'load-balance' ? null : best?.display_name ?? null,
      members: matched.map((n) => ({
        node_id: n.id,
        mihomo_name: n.mihomo_name,
        display_name: n.display_name,
        alive: true,
        delay_ms: n.latest_latency_ms,
      })),
    };
    return resp;
  },
};
