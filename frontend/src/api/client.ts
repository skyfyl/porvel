import i18n from '../i18n';
import type {
  ActiveConnectionsResponse,
  ApiResponse,
  AuditLogRow,
  ConfigRevisionRow,
  ConnectionLogDto,
  ConnectionStatsResponse,
  CooldownEntryDto,
  FetchTestResult,
  GroupDelayTestResp,
  GroupDetailDto,
  GroupFilter,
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
  SetupCompleteDto,
  SetupStatusDto,
  StaticParsePreviewResp,
  SubscriptionDto,
  SyncRunRow,
  SystemSettings,
  SystemStatus,
} from '../types';

export const IS_DEMO_MODE = import.meta.env.VITE_DEMO_MODE === 'true';

function readCsrfCookie(): string | null {
  const primary = document.cookie.match(/(?:^|;\s*)porvel_csrf=([^;]+)/);
  if (primary) return decodeURIComponent(primary[1]);
  const legacy = document.cookie.match(/(?:^|;\s*)sub_proxy_csrf=([^;]+)/);
  return legacy ? decodeURIComponent(legacy[1]) : null;
}

let cachedCsrf: string | null = null;
let onUnauthorizedCb: (() => void) | null = null;

export function setCsrfToken(token: string | null) {
  cachedCsrf = token;
}

export function setOnUnauthorized(cb: () => void) {
  onUnauthorizedCb = cb;
}

export class ApiClientError extends Error {
  code: string;
  status: number;
  constructor(status: number, code: string, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = 'ApiClientError';
    this.status = status;
    this.code = code;
  }
}

export interface ApiRequestOptions {
  signal?: AbortSignal;
  timeoutMs?: number;
  priority?: 'high' | 'low' | 'auto';
}

const DEFAULT_TIMEOUT_MS = 30_000;
const LONG_RUNNING_TIMEOUT_MS = 180_000;

async function request<T>(
  path: string,
  options: RequestInit & { timeoutMs?: number; priority?: 'high' | 'low' | 'auto' } = {}
): Promise<T> {
  const { timeoutMs = DEFAULT_TIMEOUT_MS, priority, signal: callerSignal, ...restOptions } = options;
  const method = (restOptions.method || 'GET').toUpperCase();
  const headers: Record<string, string> = {
    ...(restOptions.headers as Record<string, string> | undefined),
  };
  if (restOptions.body && !headers['Content-Type']) {
    headers['Content-Type'] = 'application/json';
  }
  if (!['GET', 'HEAD', 'OPTIONS'].includes(method)) {
    const csrf = cachedCsrf || readCsrfCookie();
    if (csrf) {
      headers['X-CSRF-Token'] = csrf;
    }
  }

  const timeoutSignal = AbortSignal.timeout(timeoutMs);
  const signal = callerSignal ? AbortSignal.any([callerSignal, timeoutSignal]) : timeoutSignal;

  const fetchInit: RequestInit & { priority?: 'high' | 'low' | 'auto' } = {
    ...restOptions,
    method,
    headers,
    credentials: 'include',
    signal,
    ...(priority ? { priority } : {}),
  };

  let resp: Response;
  try {
    resp = await fetch(`/api/v1${path}`, fetchInit);
  } catch (err) {
    if (err instanceof DOMException && err.name === 'TimeoutError') {
      throw new ApiClientError(408, 'TIMEOUT', i18n.t('errors.timeout', { ms: timeoutMs }), {
        cause: err,
      });
    }
    throw err;
  }

  if (resp.status === 401) {
    if (onUnauthorizedCb && !path.startsWith('/auth/')) {
      onUnauthorizedCb();
    }
  }

  let json: ApiResponse<T> | null = null;
  try {
    json = (await resp.json()) as ApiResponse<T>;
  } catch (err) {
    if (err instanceof DOMException && err.name === 'TimeoutError') {
      throw new ApiClientError(408, 'TIMEOUT', i18n.t('errors.timeout', { ms: timeoutMs }), {
        cause: err,
      });
    }
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    json = null;
  }

  if (!resp.ok || !json || json.error) {
    throw new ApiClientError(
      resp.status,
      json?.error?.code || 'HTTP_ERROR',
      json?.error?.message || i18n.t('errors.httpFailed', { status: resp.status })
    );
  }
  return json.data as T;
}

function toQuery(params: Record<string, unknown>): string {
  const sp = new URLSearchParams();
  Object.entries(params).forEach(([k, v]) => {
    if (v !== undefined && v !== null && v !== '') {
      sp.set(k, String(v));
    }
  });
  const s = sp.toString();
  return s ? `?${s}` : '';
}

const realApi = {
  // Auth & Setup
  getSetupStatus: () => request<SetupStatusDto>('/auth/setup-status'),
  completeSetup: async (username: string, password: string) => {
    const data = await request<SetupCompleteDto>('/auth/setup', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    });
    setCsrfToken(data.csrf_token);
    return data;
  },
  login: async (username: string, password: string) => {
    const data = await request<{ username: string; csrf_token: string; bearer_token: string }>(
      '/auth/login',
      { method: 'POST', body: JSON.stringify({ username, password }) }
    );
    setCsrfToken(data.csrf_token);
    return data;
  },
  logout: () => request('/auth/logout', { method: 'POST' }),
  me: async () => {
    const data = await request<{ authenticated: boolean; username: string; csrf_token: string }>(
      '/auth/me'
    );
    setCsrfToken(data.csrf_token);
    return data;
  },
  changePassword: (old_password: string, new_password: string) =>
    request('/auth/change-password', {
      method: 'POST',
      body: JSON.stringify({ old_password, new_password }),
    }),
  rotateProxyCredentials: () =>
    request<{ rotated: boolean; revision: number }>('/auth/rotate-proxy-credentials', {
      method: 'POST',
    }),

  // Upstreams / Subscriptions
  listSubscriptions: (params: { page?: number; page_size?: number; include_deleted?: boolean } = {}) =>
    request<PaginatedResponse<SubscriptionDto>>(`/subscriptions${toQuery(params)}`),
  createSubscription: (body: {
    name: string;
    sub_store_ref: string;
    source_type?: string;
    static_default_protocol?: 'http' | 'socks5';
    output_format?: string;
    enabled?: boolean;
    sync_interval_minutes?: number;
  }) => request<SubscriptionDto>('/subscriptions', { method: 'POST', body: JSON.stringify(body) }),
  updateSubscription: (
    id: string,
    body: Partial<{
      name: string;
      sub_store_ref: string;
      source_type: string;
      static_default_protocol: 'http' | 'socks5';
      enabled: boolean;
      sync_interval_minutes: number;
    }>
  ) => request<SubscriptionDto>(`/subscriptions/${id}`, { method: 'PATCH', body: JSON.stringify(body) }),
  deleteSubscription: (id: string) => request(`/subscriptions/${id}`, { method: 'DELETE' }),
  testSubscription: (id: string) =>
    request<FetchTestResult>(`/subscriptions/${id}/test`, {
      method: 'POST',
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
  parseStaticPreview: (content: string, default_protocol: 'http' | 'socks5' = 'http') =>
    request<StaticParsePreviewResp>('/subscriptions/parse-static-preview', {
      method: 'POST',
      body: JSON.stringify({ content, default_protocol }),
    }),
  syncSubscription: (id: string, mode: 'dry_run' | 'apply', force_apply = false) =>
    request<{ sync_run_id: string; mode: string; status: string }>(`/subscriptions/${id}/sync`, {
      method: 'POST',
      body: JSON.stringify({ mode, force_apply }),
    }),

  // Endpoints / Nodes
  listNodes: (
    params: {
      subscription_id?: string;
      protocol?: string;
      region?: string;
      udp?: string;
      status?: string;
      enabled?: boolean;
      search?: string;
      sort?: string;
      page?: number;
      page_size?: number;
    },
    reqOpts?: ApiRequestOptions
  ) => request<PaginatedResponse<NodeDto>>(`/nodes${toQuery(params)}`, reqOpts),
  listNodeRegions: (subscription_id?: string, reqOpts?: ApiRequestOptions) =>
    request<RegionOptionDto[]>(`/nodes/regions${toQuery({ subscription_id })}`, reqOpts),
  getNode: (id: string) => request<NodeDto>(`/nodes/${id}`),
  patchNode: (
    id: string,
    body: {
      enabled?: boolean;
      display_name?: string;
      resolve_status?: 'ACTIVE' | 'DELETED';
      apply_now?: boolean;
    }
  ) => request<NodeDto>(`/nodes/${id}`, { method: 'PATCH', body: JSON.stringify(body) }),
  batchUpdateNodes: (node_ids: string[], enabled: boolean, apply_now = true) =>
    request<{ updated_count: number }>('/nodes/batch', {
      method: 'POST',
      body: JSON.stringify({ node_ids, enabled, apply_now }),
    }),
  healthCheckNode: (id: string, check_egress = true) =>
    request<NodeHealthCheckRow>(`/nodes/${id}/health-check`, {
      method: 'POST',
      body: JSON.stringify({ check_egress }),
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
  getNodeHistory: (id: string) => request<NodeHistoryRow[]>(`/nodes/${id}/history`),

  // Ports
  listPorts: (
    params: {
      subscription_id?: string;
      status?: string;
      udp?: string;
      search?: string;
      page?: number;
      page_size?: number;
    },
    reqOpts?: ApiRequestOptions
  ) => request<PaginatedResponse<PortDto>>(`/ports${toQuery(params)}`, reqOpts),
  testPort: (port: number) =>
    request<{
      port: number;
      listener_up: boolean;
      proxy_connectivity_ok: boolean;
      http_ok?: boolean;
      socks5_ok?: boolean;
      udp_ok?: boolean | null;
      latency_ms?: number | null;
      egress_ip?: string | null;
      egress_country_code?: string | null;
      egress_region?: string | null;
      error_message?: string | null;
    }>(`/ports/${port}/test`, { method: 'POST', timeoutMs: LONG_RUNNING_TIMEOUT_MS }),
  batchTestPorts: () =>
    request<{ total: number; up_count: number; down_count: number }>('/ports/batch-test', {
      method: 'POST',
      body: JSON.stringify({ limit: 500 }),
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
  reassignPort: (port: number, new_port: number, confirm: boolean) =>
    request<PortDto>(`/ports/${port}/reassign`, {
      method: 'POST',
      body: JSON.stringify({ new_port, confirm }),
    }),
  revealPortCredentials: (port: number) =>
    request<PortCredentialsDto>(`/ports/${port}/credentials`, { method: 'POST' }),

  // Sync
  syncAll: (mode: 'dry_run' | 'apply', force_apply = false) =>
    request<{ sync_run_id: string; mode: string; status: string }>('/sync', {
      method: 'POST',
      body: JSON.stringify({ mode, force_apply }),
    }),
  listSyncRuns: (params: { subscription_id?: string; page?: number; page_size?: number } = {}) =>
    request<PaginatedResponse<SyncRunRow>>(`/sync-runs${toQuery(params)}`),
  getSyncRun: (id: string, reqOpts?: ApiRequestOptions) =>
    request<SyncRunRow>(`/sync-runs/${id}`, reqOpts),

  // Health
  getHealthSummary: () =>
    request<{
      total_nodes: number;
      active_runnable_nodes: number;
      latest_listener_up: number;
      latest_proxy_ok: number;
      latest_proxy_failed: number;
      udp_ok_count?: number;
      udp_failed_count?: number;
      avg_latency_ms: number | null;
    }>('/health/summary'),
  batchHealthCheck: (body: {
    node_ids?: string[];
    subscription_id?: string;
    limit?: number;
    check_egress?: boolean;
  }) =>
    request<{
      checked: number;
      proxy_ok_count: number;
      proxy_failed_count: number;
      udp_ok_count?: number;
      results: NodeHealthCheckRow[];
    }>('/health/batch-check', {
      method: 'POST',
      body: JSON.stringify(body),
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
  batchUdpCheck: (body: {
    node_ids?: string[];
    subscription_id?: string;
    only_untested?: boolean;
    limit?: number;
  }) =>
    request<{
      checked: number;
      udp_ok_count: number;
      udp_failed_count: number;
      skipped_count: number;
      results: Array<{
        node_id: string;
        port: number | null;
        listener_up: boolean;
        udp_ok: boolean | null;
        checked_at: string;
        error_message: string | null;
      }>;
    }>('/health/batch-udp-check', {
      method: 'POST',
      body: JSON.stringify(body),
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
  listHealthChecks: (limit = 100) =>
    request<NodeHealthCheckRow[]>(`/health/checks?limit=${limit}`),

  // System
  getSystemStatus: () => request<SystemStatus>('/system/status'),
  listConfigRevisions: () => request<ConfigRevisionRow[]>('/system/config-revisions'),
  rollbackConfigRevision: (id: string) =>
    request<ConfigRevisionRow>(`/system/config-revisions/${id}/rollback`, { method: 'POST' }),
  manualReload: () => request('/system/reload', { method: 'POST' }),
  getLogs: (lines = 120) => request<{ mihomo_lines: string[] }>(`/system/logs?lines=${lines}`),
  getAuditLogs: () => request<AuditLogRow[]>('/system/audit-logs'),

  // Client Connection Logs
  getActiveConnections: (
    params: { port?: number; source_ip?: string; search?: string } = {},
    reqOpts?: ApiRequestOptions
  ) => request<ActiveConnectionsResponse>(`/logs/connections/active${toQuery(params)}`, reqOpts),
  closeAllConnections: () =>
    request<{ closed: boolean; conn_id?: string | null }>('/logs/connections/active', {
      method: 'DELETE',
    }),
  closeConnection: (connId: string) =>
    request<{ closed: boolean; conn_id?: string | null }>(
      `/logs/connections/active/${encodeURIComponent(connId)}`,
      { method: 'DELETE' }
    ),
  listConnectionHistory: (
    params: {
      from?: string;
      to?: string;
      inbound_port?: number;
      inbound_kind?: string;
      source_ip?: string;
      network?: string;
      search?: string;
      sort?: string;
      page?: number;
      page_size?: number;
    } = {}
  ) => request<PaginatedResponse<ConnectionLogDto>>(`/logs/connections/history${toQuery(params)}`),
  getConnectionStats: (
    params: {
      from?: string;
      to?: string;
      inbound_port?: number;
      inbound_kind?: string;
      source_ip?: string;
      network?: string;
      search?: string;
    } = {}
  ) => request<ConnectionStatsResponse>(`/logs/connections/stats${toQuery(params)}`),
  clearConnectionHistory: () =>
    request<{ deleted_rows: number }>('/logs/connections/history', { method: 'DELETE' }),

  getSettings: () => request<SystemSettings>('/system/settings'),
  updateSettings: (body: Partial<SystemSettings>) =>
    request<SystemSettings>('/system/settings', { method: 'PATCH', body: JSON.stringify(body) }),
  listExternalCooldowns: () => request<CooldownEntryDto[]>('/system/external-api/cooldowns'),
  clearExternalCooldown: (port: number | 'all') =>
    request<{ target: string; cleared_count: number }>(`/system/external-api/cooldowns/${port}`, {
      method: 'DELETE',
    }),

  // Proxy Groups
  listGroups: () => request<ProxyGroupDto[]>('/groups'),
  getGroup: (id: string) => request<GroupDetailDto>(`/groups/${id}`),
  createGroup: (body: {
    name: string;
    group_type: string;
    enabled?: boolean;
    description?: string | null;
    filter: GroupFilter;
    include_node_ids?: string[];
    exclude_node_ids?: string[];
    priority_node_ids?: string[];
    test_url?: string | null;
    expected_status?: string | null;
    interval_secs?: number;
    timeout_ms?: number;
    tolerance_ms?: number;
    lazy?: boolean;
    max_failed_times?: number;
    lb_strategy?: string | null;
    port?: number | null;
  }) =>
    request<{ group: ProxyGroupDto; config_revision: number }>('/groups', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  updateGroup: (
    id: string,
    body: Partial<{
      name: string;
      group_type: string;
      enabled: boolean;
      description: string | null;
      filter: GroupFilter;
      include_node_ids: string[];
      exclude_node_ids: string[];
      priority_node_ids: string[];
      test_url: string | null;
      expected_status: string | null;
      interval_secs: number;
      timeout_ms: number;
      tolerance_ms: number;
      lazy: boolean;
      max_failed_times: number;
      lb_strategy: string | null;
      port: number | null;
    }>
  ) =>
    request<{ group: ProxyGroupDto; config_revision: number }>(`/groups/${id}`, {
      method: 'PATCH',
      body: JSON.stringify(body),
    }),
  deleteGroup: (id: string) =>
    request<{
      deleted: boolean;
      id: string;
      released_port: number | null;
      config_revision: number;
    }>(`/groups/${id}`, { method: 'DELETE' }),
  previewGroup: (body: {
    group_type?: string;
    filter: GroupFilter;
    include_node_ids?: string[];
    exclude_node_ids?: string[];
    priority_node_ids?: string[];
  }) =>
    request<PreviewGroupResp>('/groups/preview', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  getGroupRuntime: (id: string, reqOpts?: ApiRequestOptions) =>
    request<GroupRuntimeDto>(`/groups/${id}/runtime`, reqOpts),
  delayTestGroup: (id: string, body?: { url?: string; timeout_ms?: number }) =>
    request<GroupDelayTestResp>(`/groups/${id}/delay-test`, {
      method: 'POST',
      body: JSON.stringify(body || {}),
      timeoutMs: LONG_RUNNING_TIMEOUT_MS,
    }),
};

export type ApiClient = typeof realApi;

function createDemoApiProxy(): ApiClient {
  let demoPromise: Promise<ApiClient> | null = null;
  const loadDemo = () => {
    if (!demoPromise) {
      demoPromise = import('./demoMock').then((m) => m.demoApi as ApiClient);
    }
    return demoPromise;
  };
  return new Proxy({} as ApiClient, {
    get(_target, prop: string) {
      return async (...args: unknown[]) => {
        const mod = await loadDemo();
        const fn = (mod as unknown as Record<string, (...a: unknown[]) => unknown>)[prop];
        if (typeof fn !== 'function') {
          throw new Error(`Demo mock method not implemented: ${prop}`);
        }
        return fn(...args);
      };
    },
  });
}

export const api: ApiClient =
  import.meta.env.VITE_DEMO_MODE === 'true' ? createDemoApiProxy() : realApi;
