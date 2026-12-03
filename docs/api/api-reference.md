# API 接口参考（API Reference）

本文档逐项列出 Porvel 外部服务平面（默认 `http://<PORVEL_HOST>:8766`）的全部已实现接口，以及与之配套的管理端冷却运维接口。所有路径、参数、默认值与错误码均严格核对自 [`backend/src/api/external.rs`](../../backend/src/api/external.rs)、[`backend/src/proxy_pool.rs`](../../backend/src/proxy_pool.rs) 与 [`backend/src/api/system.rs`](../../backend/src/api/system.rs)。

> **统一响应信封**：除 `/healthz`、`/ext/v1/openapi.json`、`/ext/v1/docs` 外，所有业务接口均返回统一的 `ApiResponse<T>` 结构（详见 [data-models.md](./data-models.md)）。

---

## 一、探活与文档接口

### 1. 服务健康探活 `Implemented`

- **功能描述**：检查外部 API 监听服务是否存活，并返回当前 `external_api_enabled` 开关状态。
- **权限要求**：来源 IP 在白名单内（不受 `external_api_enabled=false` 阻断）。
- **限流/注意事项**：不含业务节点数据，可用于容器/监控存活探针。

#### 请求
`GET /healthz`

无参数。

#### 响应 (`200 OK`)

```json
{
  "status": "ok",
  "external_api_enabled": true
}
```

- **错误响应**：`403 IP_NOT_ALLOWED`。

---

### 2. 获取 OpenAPI 3.1 规范 JSON `Implemented`

- **功能描述**：返回与当前运行代码编译期同步的 OpenAPI 3.1 JSON 规范文档。
- **权限要求**：来源 IP 在白名单内。

#### 请求
`GET /ext/v1/openapi.json`

#### 响应 (`200 OK`)
返回 `application/json` 格式的 OpenAPI 3.1.0 完整规范对象。

---

### 3. 离线交互式 API 文档页面 `Implemented`

- **功能描述**：返回零外部 CDN 依赖的离线 HTML 交互式接口调试页面，可在纯局域网内浏览器直接打开测试各端点与生成 `curl` 命令。
- **权限要求**：来源 IP 在白名单内。

#### 请求
`GET /ext/v1/docs`（同时兼容 `GET /ext/v1/docs/`）

#### 响应 (`200 OK`)
返回 `text/html; charset=utf-8` 页面。

---

## 二、代理发现接口（Proxies）

### 4. 查询可用代理列表 `Implemented`

- **功能描述**：查询当前所有处于启用、活跃、已分配端口且 Mihomo 正在监听中的代理端口列表，支持多维筛选、排序与分页。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。
- **限流/注意事项**：`page_size` 自动钳制在 `1..=300`；默认 `exclude_notice=true` 会自动过滤上游公告类伪节点；默认 `include_cooldown=false` 不返回冷却中的端口。

#### 请求
`GET /ext/v1/proxies`

- **Query Parameters**：

| 名称 | 类型 | 必填 | 默认值 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| `airport` | `string` | 否 | 无 | 逗号分隔 | 按上游源筛选，支持上游代号（如 `A01,A02`）、订阅 ID 或上游源名称模糊匹配 |
| `protocol` | `string` | 否 | 无 | 逗号分隔 | 按协议筛选（不区分大小写），如 `http,socks5,vless,hysteria2,vmess,anytls` |
| `region` | `string` | 否 | 无 | 逗号分隔 | 按地区筛选，支持两字母代码或中文别名（如 `HK,US` 或 `香港,美国`） |
| `keyword` | `string` | 否 | 无 | — | 节点展示名称包含匹配（不区分大小写） |
| `exclude_keyword` | `string` | 否 | 无 | 逗号分隔 | 排除节点名称包含任一关键词的节点 |
| `exclude_notice` | `boolean` | 否 | `true` | `true` / `false` | 是否排除上游公告/流量提示类伪节点 |
| `healthy_only` | `boolean` | 否 | `false` | `true` / `false` | 为 `true` 时仅返回最近一次健康检查为 `proxy_connectivity_ok` 的节点 |
| `include_cooldown` | `boolean` | 否 | `false` | `true` / `false` | 是否包含当前处于失效冷却期（`pool_status="cooldown"`）的端口 |
| `max_latency_ms` | `integer` | 否 | 无 | `> 0` | 最大延迟上限（毫秒）；设置后自动排除无延迟数据的节点 |
| `exclude_ports` | `string` | 否 | 无 | 逗号分隔整数 | 排除指定端口号列表（如 `20001,20005`） |
| `host_mode` | `string` | 否 | `auto` | `auto` \| `lan` \| `local` | 代理地址主机模式：`auto` 按调用方 IP 自动返回本机或局域网 IP |
| `sort` | `string` | 否 | `latency_asc` | `latency_asc` \| `port_asc` \| `port_desc` \| `airport_asc` | 排序方式；`latency_asc` 将无延迟节点排在末尾 |
| `page` | `integer` | 否 | `1` | `>= 1` | 页码（从 1 开始） |
| `page_size` | `integer` | 否 | `50` | `1..=300` | 每页条数 |

#### 响应 (`200 OK`)

```json
{
  "data": {
    "items": [
      {
        "port": 20051,
        "host": "192.168.1.100",
        "http_proxy": "http://192.168.1.100:20051",
        "socks5_proxy": "socks5://192.168.1.100:20051",
        "auth_required": false,
        "reachable_from_caller": true,
        "airport_id": "sub-uuid-002",
        "airport_code": "A02",
        "airport_name": "Provider-Beta",
        "node_id": "node-uuid-051",
        "node_name": "HK-Line-01",
        "protocol": "vless",
        "region": "HK",
        "pool_status": "ready",
        "cooldown_until": null,
        "consecutive_failures": 0,
        "health": {
          "listener_status": "listener_up",
          "proxy_status": "proxy_connectivity_ok",
          "latency_ms": 63,
          "egress_ip": "203.0.113.10",
          "checked_at": "2026-11-28T05:20:00Z"
        }
      }
    ],
    "total": 45,
    "page": 1,
    "page_size": 50
  },
  "meta": {
    "request_id": "req_01f8a8e3b94a4f9d8f441234567890ab"
  },
  "error": null
}
```

- **错误响应**：`403 IP_NOT_ALLOWED`、`403 EXTERNAL_API_DISABLED`、`500 DATABASE_ERROR`。

---

### 5. 查询单个代理端口详情 `Implemented`

- **功能描述**：按端口号查询该 Mixed 端口的实时代理地址、所属上游源端点信息、最新健康状态与冷却熔断状态。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。

#### 请求
`GET /ext/v1/proxies/{port}`

- **Path Parameters**：

| 名称 | 类型 | 必填 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- |
| `port` | `integer` (`u16`) | 是 | `1..=65535` | 本地 Mixed 代理端口号 |

- **Query Parameters**：

| 名称 | 类型 | 必填 | 默认值 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| `host_mode` | `string` | 否 | `auto` | `auto` \| `lan` \| `local` | 代理地址主机模式 |

#### 响应 (`200 OK`)

```json
{
  "data": {
    "port": 20051,
    "host": "192.168.1.100",
    "http_proxy": "http://192.168.1.100:20051",
    "socks5_proxy": "socks5://192.168.1.100:20051",
    "auth_required": false,
    "reachable_from_caller": true,
    "airport_id": "sub-uuid-002",
    "airport_code": "A02",
    "airport_name": "Provider-Beta",
    "node_id": "node-uuid-051",
    "node_name": "HK-Line-01",
    "protocol": "vless",
    "region": "HK",
    "pool_status": "ready",
    "cooldown_until": null,
    "consecutive_failures": 0,
    "health": {
      "listener_status": "listener_up",
      "proxy_status": "proxy_connectivity_ok",
      "latency_ms": 63,
      "egress_ip": "203.0.113.10",
      "checked_at": "2026-11-28T05:20:00Z"
    }
  },
  "meta": {
    "request_id": "req_7c1d4f20a82d4d2f9900abcdef123456"
  },
  "error": null
}
```

- **错误响应**：`403 IP_NOT_ALLOWED`、`403 EXTERNAL_API_DISABLED`、`404 PORT_NOT_FOUND`。

---

## 三、代理池选路与熔断接口（Proxy Pool）

### 6. 智能挑选代理（GET 快捷版） `Implemented`

- **功能描述**：按指定筛选条件和选路策略（最低延迟、轮询、随机、会话粘性）一键挑选 `1..=20` 个不重复且未处于冷却状态的可用代理。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。
- **限流/注意事项**：
  - `count` 自动钳制在 `1..=20`。
  - 默认 `healthy_only=true` 且 `fallback_unchecked=true`：优先从已测通节点中挑选；若当前条件尚未做过健康检测，自动降级从未检测（非失败）节点中挑选，并在 `selection_note` 中返回 `"fallback_to_unchecked"`。
  - 当 `strategy=sticky` 时，必须提供非空 `session_key`。

#### 请求
`GET /ext/v1/proxies/pick`

- **Query Parameters**：

| 名称 | 类型 | 必填 | 默认值 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| `strategy` | `string` | 否 | `lowest_latency` | `lowest_latency` \| `round_robin` \| `random` \| `sticky` | 挑选策略 |
| `count` | `integer` | 否 | `1` | `1..=20` | 一次挑选的唯一代理数量 |
| `session_key` | `string` | 条件必填 | 无 | `strategy=sticky` 时必填 | 会话标识（采用 Rendezvous Hashing 保持粘性稳定） |
| `airport` | `string` | 否 | 无 | 逗号分隔 | 上游源过滤（代号 / ID / 名称） |
| `protocol` | `string` | 否 | 无 | 逗号分隔 | 协议过滤 |
| `region` | `string` | 否 | 无 | 逗号分隔 | 地区过滤（支持代码与中文） |
| `keyword` | `string` | 否 | 无 | — | 名称包含匹配 |
| `exclude_keyword` | `string` | 否 | 无 | 逗号分隔 | 名称排除关键词 |
| `exclude_notice` | `boolean` | 否 | `true` | `true` / `false` | 排除公告伪节点 |
| `healthy_only` | `boolean` | 否 | `true` | `true` / `false` | 优先仅选已测通节点 |
| `fallback_unchecked` | `boolean` | 否 | `true` | `true` / `false` | 当 `healthy_only=true` 无命中时，是否降级允许尚未检测节点 |
| `max_latency_ms` | `integer` | 否 | 无 | `> 0` | 最大延迟上限（毫秒） |
| `exclude_ports` | `string` | 否 | 无 | 逗号分隔整数 | 排除已尝试或不想选中的端口号 |
| `host_mode` | `string` | 否 | `auto` | `auto` \| `lan` \| `local` | 代理地址主机模式 |

#### 响应 (`200 OK`)

```json
{
  "data": {
    "strategy": "lowest_latency",
    "matched_pool_size": 45,
    "selection_note": null,
    "proxy": {
      "port": 20051,
      "host": "192.168.1.100",
      "http_proxy": "http://192.168.1.100:20051",
      "socks5_proxy": "socks5://192.168.1.100:20051",
      "auth_required": false,
      "reachable_from_caller": true,
      "airport_id": "sub-uuid-002",
      "airport_code": "A02",
      "airport_name": "Provider-Beta",
      "node_id": "node-uuid-051",
      "node_name": "HK-Line-01",
      "protocol": "vless",
      "region": "HK",
      "pool_status": "ready",
      "cooldown_until": null,
      "consecutive_failures": 0,
      "health": {
        "listener_status": "listener_up",
        "proxy_status": "proxy_connectivity_ok",
        "latency_ms": 63,
        "egress_ip": "203.0.113.10",
        "checked_at": "2026-11-28T05:20:00Z"
      }
    },
    "proxies": [
      {
        "port": 20051,
        "host": "192.168.1.100",
        "http_proxy": "http://192.168.1.100:20051",
        "socks5_proxy": "socks5://192.168.1.100:20051",
        "auth_required": false,
        "reachable_from_caller": true,
        "airport_id": "sub-uuid-002",
        "airport_code": "A02",
        "airport_name": "Provider-Beta",
        "node_id": "node-uuid-051",
        "node_name": "HK-Line-01",
        "protocol": "vless",
        "region": "HK",
        "pool_status": "ready",
        "cooldown_until": null,
        "consecutive_failures": 0,
        "health": {
          "listener_status": "listener_up",
          "proxy_status": "proxy_connectivity_ok",
          "latency_ms": 63,
          "egress_ip": "203.0.113.10",
          "checked_at": "2026-11-28T05:20:00Z"
        }
      }
    ]
  },
  "meta": {
    "request_id": "req_33b11b4489cd41129c00ffeeddccbbaa"
  },
  "error": null
}
```

- **错误响应**：`400 INVALID_STRATEGY`、`400 INVALID_PARAM`、`403 IP_NOT_ALLOWED`、`403 EXTERNAL_API_DISABLED`、`503 NO_PROXY_AVAILABLE`（附带 `details.cooldown_count` 与 `details.earliest_recovery_at`）。

---

### 7. 智能挑选代理（POST 复杂条件版） `Implemented`

- **功能描述**：与 `GET /ext/v1/proxies/pick` 能力完全等价，适合传入较长的 `exclude_ports` 数组或多维数组条件。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。

#### 请求
`POST /ext/v1/proxies/pick`

- **Headers**：`Content-Type: application/json`（必填）
- **Request Body**：

| 字段 | 类型 | 必填 | 默认值 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| `strategy` | `string` | 否 | `"lowest_latency"` | `lowest_latency` \| `round_robin` \| `random` \| `sticky` | 挑选策略 |
| `count` | `integer` | 否 | `1` | `1..=20` | 返回唯一代理数量 |
| `session_key` | `string \| null` | 条件必填 | `null` | `strategy="sticky"` 时非空 | 会话粘性键 |
| `airports` | `string[]` | 否 | `[]` | — | 上游源过滤列表（代号 / ID / 名称） |
| `protocols` | `string[]` | 否 | `[]` | — | 协议过滤列表 |
| `regions` | `string[]` | 否 | `[]` | — | 地区过滤列表（如 `["HK", "SG"]`） |
| `keyword` | `string \| null` | 否 | `null` | — | 节点名称包含关键词 |
| `exclude_keywords` | `string[]` | 否 | `[]` | — | 排除关键词列表 |
| `exclude_notice` | `boolean` | 否 | `true` | — | 排除公告伪节点 |
| `healthy_only` | `boolean` | 否 | `true` | — | 优先仅选已测通节点 |
| `fallback_unchecked` | `boolean` | 否 | `true` | — | 无检测记录时允许降级从未检测节点挑选 |
| `max_latency_ms` | `integer \| null` | 否 | `null` | `> 0` | 延迟上限（毫秒） |
| `exclude_ports` | `integer[]` | 否 | `[]` | `1..=65535` | 要排除的端口数组 |
| `host_mode` | `string` | 否 | `"auto"` | `auto` \| `lan` \| `local` | 代理主机模式 |

#### 请求示例

```json
{
  "strategy": "sticky",
  "session_key": "agent-session-001",
  "regions": ["US", "JP"],
  "protocols": ["vless", "hysteria2"],
  "exclude_ports": [20051, 20052],
  "count": 2
}
```

#### 响应 (`200 OK`)
结构与 `GET /ext/v1/proxies/pick` 完全一致。

---

### 8. 上报代理端口失效（触发冷却熔断） `Implemented`

- **功能描述**：外部程序使用某端口发生连接超时、被目标站封禁或代理错误时调用。当连续失败次数达到系统阈值（默认 `1` 次）后，端口进入内存态冷却期（默认 60 秒起步，连续失败按 `base * 2^(n - threshold)` 指数退避，最高不超过 `external_api_cooldown_max_secs`），冷却期间自动从 `/pick` 候选池剔除。**不会修改 Mihomo 配置或删除数据库端口映射**。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。
- **限流/注意事项**：单源 IP 限流 **120 次/分钟**；`trigger_health_check=true` 按同端口 60 秒去重。

#### 请求
`POST /ext/v1/proxies/{port}/report-failure`

- **Path Parameters**：`port`（`u16`，必填，代理端口号）
- **Headers**：如传 Body，需 `Content-Type: application/json`（Body 本身可省略）
- **Request Body**（可选）：

| 字段 | 类型 | 必填 | 默认值 | 约束 | 说明 |
| :--- | :--- | :---: | :--- | :--- | :--- |
| `reason` | `string \| null` | 否 | `null` | 截断至 128 字符并自动脱敏 | 故障原因（如 `connect_timeout`、`http_403`） |
| `target` | `string \| null` | 否 | `null` | 可选 | 发生失败的目标站点说明 |
| `cooldown_seconds` | `integer \| null` | 否 | `null` | 钳制在 `10..=max_secs` | 调用方建议的冷却秒数；不传则按指数退避自动计算 |
| `trigger_health_check` | `boolean` | 否 | `false` | — | 是否异步触发后台真实健康检测（测通则自动提前解封） |

#### 请求示例

```json
{
  "reason": "connect_timeout",
  "cooldown_seconds": 90,
  "trigger_health_check": true
}
```

#### 响应 (`200 OK`)

```json
{
  "data": {
    "port": 20051,
    "pool_status": "cooldown",
    "consecutive_failures": 1,
    "cooldown_seconds": 90,
    "cooldown_until": "2026-11-28T05:26:30Z",
    "health_check_scheduled": true
  },
  "meta": {
    "request_id": "req_a1b2c3d4e5f64789a0b1c2d3e4f56789"
  },
  "error": null
}
```

- **错误响应**：`403 IP_NOT_ALLOWED`、`403 EXTERNAL_API_DISABLED`、`404 PORT_NOT_FOUND`、`429 RATE_LIMITED`。

---

### 9. 上报代理端口成功（立即清除冷却） `Implemented`

- **功能描述**：外部程序验证端口恢复可用后调用，立即归零 `consecutive_failures` 并清除该端口的冷却状态。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。
- **限流/注意事项**：单源 IP 限流 **120 次/分钟**。

#### 请求
`POST /ext/v1/proxies/{port}/report-success`

- **Path Parameters**：`port`（`u16`，必填）

#### 响应 (`200 OK`)

```json
{
  "data": {
    "port": 20051,
    "pool_status": "ready",
    "cleared_cooldown": true
  },
  "meta": {
    "request_id": "req_1122334455664778899aabbccddeeff0"
  },
  "error": null
}
```

- **错误响应**：`403 IP_NOT_ALLOWED`、`403 EXTERNAL_API_DISABLED`、`404 PORT_NOT_FOUND`、`429 RATE_LIMITED`。

---

## 四、元数据与统计接口（Metadata）

### 10. 查询已启用上游源摘要 `Implemented`

- **功能描述**：列出所有已启用且未删除的上游源及其当前监听端口数、就绪数、冷却数与健康数。**严格不返回原始订阅 URL 或静态代理账密**。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。

#### 请求
`GET /ext/v1/airports`

#### 响应 (`200 OK`)

```json
{
  "data": [
    {
      "id": "sub-uuid-001",
      "short_code": "A01",
      "name": "Provider-Alpha",
      "total_ports": 44,
      "ready_ports": 44,
      "cooldown_ports": 0,
      "healthy_ports": 12,
      "last_success_at": "2026-11-28T04:20:00Z"
    }
  ],
  "meta": {
    "request_id": "req_fedcba98765443210fedcba987654321"
  },
  "error": null
}
```

---

### 11. 查询代理池全局统计 `Implemented`

- **功能描述**：汇总当前活跃代理端口总数、就绪数、冷却数、健康数、未检测数，以及按协议与按推断地区的节点分布。
- **权限要求**：来源 IP 在白名单内 + `external_api_enabled = true`。

#### 请求
`GET /ext/v1/stats`

#### 响应 (`200 OK`)

```json
{
  "data": {
    "total_active_ports": 217,
    "ready_ports": 216,
    "cooldown_ports": 1,
    "healthy_ports": 35,
    "unchecked_ports": 180,
    "airports_count": 3,
    "protocols": {
      "anytls": 2,
      "hysteria2": 90,
      "vless": 81,
      "vmess": 44
    },
    "regions": {
      "HK": 45,
      "JP": 38,
      "SG": 24,
      "US": 52,
      "OTHER": 10
    }
  },
  "meta": {
    "request_id": "req_001122334455466778899aabbccddeef"
  },
  "error": null
}
```

---

## 五、配套管理端运维接口（仅本机 `127.0.0.1:8765`）

以下接口**不暴露在 `8766` 端口**，仅供本机管理员运维外部代理池冷却状态：

### 12. 查询当前冷却端口列表 `Implemented` `Admin Only`
- **请求**：`GET http://127.0.0.1:8765/api/v1/system/external-api/cooldowns`（需管理员 `Authorization: Bearer <token>` 或 Cookie）
- **响应 `data`**：`CooldownEntryDto[]`（见 [data-models.md](./data-models.md)）

### 13. 手动解除冷却状态 `Implemented` `Admin Only`
- **请求**：`DELETE http://127.0.0.1:8765/api/v1/system/external-api/cooldowns/{port}`（`{port}` 为具体端口号或 `all`，需管理员认证）
- **响应 `data`**：`{ "target": "20051", "cleared_count": 1 }`
