# JavaScript / TypeScript 调用示例

以下示例适用于 **Node.js 18+**（原生 `fetch`，零额外依赖即可操作控制面 API）。

```bash
export PORVEL_EXT_URL="http://192.168.1.100:8766"
```

---

## 完整 TypeScript 客户端封装（含选路、避障重试与错误处理）

```ts
export interface ApiResponse<T> {
  data: T | null;
  meta: { request_id: string };
  error: {
    code: string;
    message: string;
    details: Record<string, unknown>;
  } | null;
}

export interface ExtProxyHealth {
  listener_status: string | null;
  proxy_status: string | null;
  latency_ms: number | null;
  egress_ip: string | null;
  checked_at: string | null;
}

export interface ExtProxy {
  port: number;
  host: string;
  http_proxy: string;
  socks5_proxy: string;
  auth_required: boolean;
  reachable_from_caller: boolean;
  airport_id: string;
  airport_code: string;
  airport_name: string;
  node_id: string;
  node_name: string;
  protocol: string;
  region: string | null;
  pool_status: 'ready' | 'cooldown';
  cooldown_until: string | null;
  consecutive_failures: number;
  health: ExtProxyHealth;
}

export interface PickRequest {
  strategy?: 'lowest_latency' | 'round_robin' | 'random' | 'sticky';
  count?: number;
  session_key?: string;
  airports?: string[];
  protocols?: string[];
  regions?: string[];
  keyword?: string;
  exclude_keywords?: string[];
  exclude_notice?: boolean;
  healthy_only?: boolean;
  fallback_unchecked?: boolean;
  max_latency_ms?: number;
  exclude_ports?: number[];
  host_mode?: 'auto' | 'lan' | 'local';
}

export interface PickResponse {
  strategy: string;
  matched_pool_size: number;
  selection_note: string | null;
  proxy: ExtProxy;
  proxies: ExtProxy[];
}

export class PorvelApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
    public readonly requestId: string,
    public readonly details: Record<string, unknown> = {}
  ) {
    super(`[${code}] ${message} (HTTP ${status}, req=${requestId})`);
  }
}

export class PorvelClient {
  private readonly baseUrl: string;

  constructor(baseUrl = process.env.PORVEL_EXT_URL || 'http://127.0.0.1:8766') {
    this.baseUrl = baseUrl.replace(/\/+$/, '');
  }

  private async request<T>(path: string, init?: RequestInit): Promise<T> {
    const resp = await fetch(`${this.baseUrl}${path}`, {
      ...init,
      headers: {
        ...(init?.body ? { 'Content-Type': 'application/json' } : {}),
        ...(init?.headers ?? {}),
      },
      signal: AbortSignal.timeout(5000),
    });

    const json = (await resp.json()) as ApiResponse<T>;
    if (!resp.ok || json.error || json.data === null) {
      throw new PorvelApiError(
        resp.status,
        json.error?.code ?? 'HTTP_ERROR',
        json.error?.message ?? `HTTP ${resp.status}`,
        json.meta?.request_id ?? 'unknown',
        json.error?.details ?? {}
      );
    }
    return json.data;
  }

  /** 查询可用代理列表 */
  async listProxies(params: Record<string, string | number | boolean | undefined> = {}) {
    const qs = new URLSearchParams();
    for (const [k, v] of Object.entries(params)) {
      if (v !== undefined) qs.set(k, String(v));
    }
    const suffix = qs.toString() ? `?${qs.toString()}` : '';
    return this.request<{ items: ExtProxy[]; total: number; page: number; page_size: number }>(
      `/ext/v1/proxies${suffix}`
    );
  }

  /** 按策略智能挑选代理（POST） */
  async pick(req: PickRequest = {}): Promise<PickResponse> {
    return this.request<PickResponse>('/ext/v1/proxies/pick', {
      method: 'POST',
      body: JSON.stringify(req),
    });
  }

  /** 上报端口失效触发冷却 */
  async reportFailure(
    port: number,
    opts: { reason?: string; cooldown_seconds?: number; trigger_health_check?: boolean } = {}
  ) {
    return this.request<{
      port: number;
      pool_status: string;
      consecutive_failures: number;
      cooldown_seconds: number;
      cooldown_until: string | null;
      health_check_scheduled: boolean;
    }>(`/ext/v1/proxies/${port}/report-failure`, {
      method: 'POST',
      body: JSON.stringify(opts),
    });
  }

  /** 上报端口成功清除冷却 */
  async reportSuccess(port: number) {
    return this.request<{ port: number; pool_status: string; cleared_cooldown: boolean }>(
      `/ext/v1/proxies/${port}/report-success`,
      { method: 'POST' }
    );
  }

  /**
   * 带自动换端点与失效上报的高阶执行器
   */
  async withProxyRetry<T>(
    pickReq: PickRequest,
    task: (proxy: ExtProxy) => Promise<T>,
    maxAttempts = 3
  ): Promise<T> {
    const triedPorts: number[] = [...(pickReq.exclude_ports ?? [])];
    let lastError: unknown;

    for (let attempt = 1; attempt <= maxAttempts; attempt++) {
      const picked = await this.pick({ ...pickReq, exclude_ports: triedPorts });
      const proxy = picked.proxy;
      triedPorts.push(proxy.port);

      try {
        const result = await task(proxy);
        return result;
      } catch (err) {
        lastError = err;
        // 异步上报失效，不影响下一次切换速度
        await this.reportFailure(proxy.port, {
          reason: err instanceof Error ? err.message.slice(0, 100) : 'task_failed',
          trigger_health_check: true,
        }).catch(() => {});
      }
    }
    throw lastError;
  }
}

// === 使用示例 ===
async function main() {
  const client = new PorvelClient();

  try {
    // 1. 查看香港低延迟端点
    const picked = await client.pick({
      regions: ['HK'],
      strategy: 'lowest_latency',
      count: 1,
    });
    console.log('Picked HTTP Proxy:', picked.proxy.http_proxy);
    console.log('Picked SOCKS5 Proxy:', picked.proxy.socks5_proxy);

    // 2. 在业务中配合 undici ProxyAgent / axios / Playwright 使用：
    //    Playwright: chromium.launch({ proxy: { server: picked.proxy.http_proxy } })
    //    undici:     new ProxyAgent(picked.proxy.http_proxy)
  } catch (err) {
    if (err instanceof PorvelApiError) {
      if (err.code === 'NO_PROXY_AVAILABLE') {
        console.error('当前无可用代理，最早恢复时间:', err.details.earliest_recovery_at);
      } else if (err.code === 'IP_NOT_ALLOWED') {
        console.error('客户端 IP 未在白名单内，请联系管理员配置');
      } else {
        console.error(err.message);
      }
    } else {
      throw err;
    }
  }
}

main();
```
