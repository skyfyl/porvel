# 外部系统集成指南（Integration Guide）

本指南面向生产级外部系统（数据采集/爬虫集群、自动化测试平台、AI Agent 编排器与微服务网关），总结端到端接入流程与工程最佳实践。

---

## 1. 典型业务对接流程

### 1.1 弹性请求与自动避障重试流程（推荐）

当外部任务需要高成功率地通过代理请求目标站点时，推荐使用「**挑选 -> 使用 -> 失败上报 + 避重重试 -> 成功恢复**」闭环：

```mermaid
sequenceDiagram
    participant App as 外部业务程序
    participant ExtAPI as Porvel External API (:8766)
    participant Proxy as Mixed Proxy Port (:200xx)
    participant Target as 目标网站 / 上游 API

    App->>ExtAPI: POST /ext/v1/proxies/pick<br/>(regions=["HK"], strategy="lowest_latency", exclude_ports=[])
    ExtAPI-->>App: 200 OK -> port=20051 (http_proxy / socks5_proxy)

    App->>Proxy: 经由 http://host:20051 请求 Target
    Proxy->>Target: 转发请求
    Target--xProxy: 连接超时 / 502 / 目标限流
    Proxy-->>App: 超时或失败

    par 异步上报失效（不阻塞重试）
        App->>ExtAPI: POST /ext/v1/proxies/20051/report-failure<br/>{"reason":"timeout","trigger_health_check":true}
        ExtAPI-->>App: 200 OK (cooldown=60s)
    and 立即切换下一个可用端点
        App->>ExtAPI: POST /ext/v1/proxies/pick<br/>(regions=["HK"], exclude_ports=[20051])
        ExtAPI-->>App: 200 OK -> port=20082
    end

    App->>Proxy: 经由 http://host:20082 重试请求 Target
    Proxy->>Target: 转发请求
    Target-->>Proxy: 200 OK
    Proxy-->>App: 200 OK
```

### 1.2 会话粘性流程（AI Agent / 浏览器自动化）

对于需要登录态或多步连续交互的任务（同一会话希望保持相同出口 IP）：
1. 为每个独立任务生成稳定的 `session_key`（如 `f"session-{user_id}-{task_id}"`）。
2. 调用 `GET /ext/v1/proxies/pick?strategy=sticky&session_key=<key>&region=US`。
3. 服务端使用 **Rendezvous Hashing（最高随机权重哈希）** 选路：只要该端口未失效且未冷却，每次调用均稳定返回同一个端口；一旦该端口进入冷却或端点下线，**仅受影响会话平滑漂移至次优端口**，不会造成其他正常会话发生全局雪崩切换。

---

## 2. 工程化最佳实践

### 2.1 控制面直连，严禁走系统代理（最常见踩坑）

调用 `http://<PORVEL_HOST>:8766/ext/v1/*` 属于局域网控制面通信：
- **cURL**：始终附加 `--noproxy '*'`，或将宿主机 IP 加入 `NO_PROXY`。
- **Python `httpx`**：控制面客户端创建时设置 `httpx.Client(trust_env=False)`；代理转发客户端则显式传入 `proxy=picked["http_proxy"]`（或 `socks5://`）。
- **Python `requests`**：控制面 `session.trust_env = False`。
- **Node.js**：原生 `fetch` 默认不读环境变量代理，如使用 `undici` / `axios` 请显式关闭控制面客户端的 `proxy`。

### 2.2 区分「代理故障」与「目标站点自身错误」

调用 `POST /ext/v1/proxies/{port}/report-failure` 时请注意区分错误来源：
- **应上报失效**：TCP 连接超时、代理握手失败、TLS 握手重置、代理返回 `502`/`504`、或出口 IP 被目标站封禁（此时可传 `cooldown_seconds: 300`）。
- **不应上报失效**：目标业务接口返回 `400`/`404`/`422` 等正常业务错误——否则会导致大量健康端点被误冷却，触发全池 `503 NO_PROXY_AVAILABLE`。

### 2.3 冷启动与健康筛选策略

- `/ext/v1/proxies/pick` 默认 `healthy_only=true` 且 `fallback_unchecked=true`：
  - 若后台已做过健康检测，优先挑选 `proxy_connectivity_ok` 端点；
  - 若刚部署/同步尚未执行健康检测，自动降级挑选尚未检测的活跃监听端点（响应中 `selection_note: "fallback_to_unchecked"`），避免冷启动不可用。
- 若业务对连通性有严格要求、不接受未检测端点，可传 `healthy_only=true&fallback_unchecked=false`。

### 2.4 超时、退避与批量获取建议

| 场景 | 推荐配置 |
| :--- | :--- |
| 控制面 API 超时 | 连接超时 `2s`，总超时 `5s`（正常响应 < 15ms） |
| 代理数据请求超时 | 连接超时 `6–10s`，读写超时 `15–30s`（取决于目标网站与跨境线路） |
| 单次任务最大换节点次数 | 建议 `3` 次，每次将已失败端口追加到 `exclude_ports` |
| 全池 `503 NO_PROXY_AVAILABLE` 处理 | 读取 `error.details.earliest_recovery_at`，等待至恢复时间或放宽 `region`/`max_latency_ms` 筛选条件 |
| 高并发 Worker 批量获取 | 使用 `POST /ext/v1/proxies/pick` 配合 `strategy: "round_robin"` 或一次性 `count: 10`（上限 20）批量领取，减少控制面调用次数 |
| 全量列表分页遍历 | `GET /ext/v1/proxies?page=1&page_size=200`，循环至 `page * page_size >= total` |

### 2.5 向后兼容处理建议

- **未知枚举与空值**：`region`、`health.latency_ms`、`health.egress_ip`、`health.proxy_status` 均可能为 `null`，客户端解析时需做好空值兜底。
- **动态认证兼容**：始终检查响应中的 `auth_required` 字段；当前默认 `false`（免密直连），若未来管理员开启认证且允许下发凭据，`http_proxy` / `socks5_proxy` 会自动包含 `user:pass@`，无需修改解析逻辑。
- **可达性检查**：建议在局域网客户端启动自检时校验 `reachable_from_caller === true`，若为 `false` 立即告警提示管理员检查 `listen_ip` 或 `PORVEL_PUBLIC_HOST` 配置。
