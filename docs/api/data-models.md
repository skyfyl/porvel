# 数据模型与枚举规范（Data Models）

本文档定义外部代理 API 中所有公共数据结构、字段类型、约束条件与枚举约定，与 [openapi.yaml](./openapi.yaml) 及后端 Rust 结构体完全一致。

---

## 1. 统一响应信封（`ApiResponse<T>`）

所有 `/ext/v1/*` 业务接口（除 `/ext/v1/openapi.json`、`/ext/v1/docs` 与 `/healthz`）均使用统一信封包装：

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `data` | `T \| null` | 是 | 业务响应数据；请求失败时为 `null` |
| `meta` | `ResponseMeta` | 是 | 元信息对象，包含本次请求追踪 ID |
| `meta.request_id` | `string` | 是 | 格式为 `req_<32位十六进制UUID>`，用于服务端日志排障关联 |
| `error` | `ApiErrorBody \| null` | 是 | 错误信息对象；请求成功时为 `null` |

---

## 2. 核心业务模型

### 2.1 `ExtProxyDto`（代理端口对象）

| 字段 | 类型 | 必填 | 约束 / 格式 | 业务含义 |
| :--- | :--- | :---: | :--- | :--- |
| `port` | `integer` | 是 | `1..=65535` | 该端点对应的独立本地 Mixed 代理端口 |
| `host` | `string` | 是 | IPv4 / IPv6 字符串 | 按调用方源 IP、`PORVEL_PUBLIC_HOST` 与 `host_mode` 解析出的代理连接主机 |
| `http_proxy` | `string` | 是 | URI | 可直接用于客户端的 HTTP Proxy URL（如 `http://192.168.1.100:20051`） |
| `socks5_proxy` | `string` | 是 | URI | 可直接用于客户端的 SOCKS5 Proxy URL（如 `socks5://192.168.1.100:20051`） |
| `auth_required` | `boolean` | 是 | — | 当前代理端口是否开启用户名/密码认证 |
| `reachable_from_caller` | `boolean` | 是 | — | 按当前 Mihomo `listen_ip` 判断调用方是否能直连该代理端口（例如 `listen_ip=127.0.0.1` 而调用方在局域网时为 `false`） |
| `airport_id` | `string` | 是 | UUID | 所属上游源内部唯一 ID（为保持协议向后兼容保留字段名） |
| `airport_code` | `string` | 是 | 如 `A01`、`A02` | 所属上游源短码（Provider Code） |
| `airport_name` | `string` | 是 | — | 所属上游源显示名称 |
| `node_id` | `string` | 是 | UUID | 端点内部唯一 ID |
| `node_name` | `string` | 是 | — | 端点展示名称 |
| `protocol` | `string` | 是 | 小写协议名 | 出站代理协议（如 `http`、`socks5`、`ss`、`ssr`、`vmess`、`vless`、`trojan`、`hysteria2`、`tuic`、`anytls`、`wireguard`） |
| `region` | `string \| null` | 是 | 两位地区码或 `null` | 从端点名自动推断的标准地区码，无法识别时为 `null` |
| `pool_status` | `string` | 是 | `"ready"` \| `"cooldown"` | 代理池运行时状态 |
| `cooldown_until` | `string \| null` | 是 | RFC 3339 UTC 时间 | 处于冷却态时的预计恢复时间；`ready` 时为 `null` |
| `consecutive_failures` | `integer` | 是 | `>= 0` | 外部程序累计上报的连续失败次数 |
| `health` | `ExtProxyHealthDto` | 是 | 对象 | 最近一次平台健康检测快照 |

### 2.2 `ExtProxyHealthDto`（健康快照）

| 字段 | 类型 | 必填 | 约束 / 枚举 | 说明 |
| :--- | :--- | :---: | :--- | :--- |
| `listener_status` | `string \| null` | 是 | `"listener_up"` \| `"listener_down"` \| `null` | 最近一次 TCP 监听检查状态 |
| `proxy_status` | `string \| null` | 是 | `"proxy_connectivity_ok"` \| `"proxy_partial"` \| `"proxy_failed"` \| `"skipped"` \| `null` | 最近一次双协议连通性检测结果；尚未检测过时为 `null` |
| `latency_ms` | `integer \| null` | 是 | 毫秒 | 最近一次测通平均延迟（HTTP 与 SOCKS5 均值） |
| `egress_ip` | `string \| null` | 是 | IP 字符串 | 最近一次可选出口 IP 检测结果 |
| `checked_at` | `string \| null` | 是 | RFC 3339 UTC 时间 | 最近一次检测时间 |

### 2.3 `ExtProxyListResponse`（代理分页列表）

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `items` | `ExtProxyDto[]` | 是 | 当前页代理列表 |
| `total` | `integer` | 是 | 满足筛选条件的代理总数 |
| `page` | `integer` | 是 | 当前页码（从 1 开始） |
| `page_size` | `integer` | 是 | 每页条数（`1..=300`） |

### 2.4 `ExtPickResponse`（智能挑选结果）

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `strategy` | `string` | 是 | 实际执行的选路策略名 |
| `matched_pool_size` | `integer` | 是 | 筛选后参与挑选的候选池大小 |
| `selection_note` | `string \| null` | 是 | 附加提示；当发生冷启动降级时为 `"fallback_to_unchecked"`，否则为 `null` |
| `proxy` | `ExtProxyDto` | 是 | 选中的首个代理（便于 `count=1` 时直接读取） |
| `proxies` | `ExtProxyDto[]` | 是 | 选中的全部代理数组（长度为 `1..=min(count, matched_pool_size)`，端口不重复） |

### 2.5 `ExtAirportDto`（上游源摘要）

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `id` | `string` | 是 | 上游源内部 UUID |
| `short_code` | `string` | 是 | 上游代号（如 `A01`） |
| `name` | `string` | 是 | 上游源显示名 |
| `total_ports` | `integer` | 是 | 该上游源当前监听中的总端口数 |
| `ready_ports` | `integer` | 是 | 未处于冷却中的可用端口数 |
| `cooldown_ports` | `integer` | 是 | 处于冷却熔断中的端口数 |
| `healthy_ports` | `integer` | 是 | 最近检测为 `proxy_connectivity_ok` 的端口数 |
| `last_success_at` | `string \| null` | 是 | 最近一次同步成功时间（RFC 3339） |

### 2.6 `ExtStatsDto`（全局统计）

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `total_active_ports` | `integer` | 是 | 当前监听中的总活跃端口数 |
| `ready_ports` | `integer` | 是 | 未处于冷却中的端口数 |
| `cooldown_ports` | `integer` | 是 | 冷却中的端口数 |
| `healthy_ports` | `integer` | 是 | 最近检测通过的端口数 |
| `unchecked_ports` | `integer` | 是 | 尚未执行过健康检测的端口数 |
| `airports_count` | `integer` | 是 | 已启用上游源数量 |
| `protocols` | `Record<string, integer>` | 是 | 按协议统计的端口数（键排序） |
| `regions` | `Record<string, integer>` | 是 | 按地区码统计的端口数（未识别归入 `"OTHER"`） |

### 2.7 `CooldownEntryDto`（管理端冷却条目，仅 `:8765`）

| 字段 | 类型 | 必填 | 说明 |
| :--- | :--- | :---: | :--- |
| `port` | `integer` | 是 | 处于冷却的端口号 |
| `consecutive_failures` | `integer` | 是 | 连续失败上报次数 |
| `total_failures` | `integer` | 是 | 本次服务运行期累计失败次数 |
| `cooldown_until` | `string` | 是 | 冷却到期时间（RFC 3339） |
| `remaining_seconds` | `integer` | 是 | 距离自动恢复的剩余秒数 |
| `last_failure_reason` | `string \| null` | 是 | 最近一次脱敏后的失败原因 |
| `last_reporter_ip` | `string \| null` | 是 | 最近一次上报者的来源 IP |
| `last_reported_at` | `string \| null` | 是 | 最近一次上报时间（RFC 3339） |

---

## 3. 枚举与内置映射规则

### 3.1 选路策略（`strategy`）

| 枚举值 | 行为说明 | 适用场景 |
| :--- | :--- | :--- |
| `lowest_latency` | 按 `(latency_ms ?? ∞, port)` 升序选取最低延迟端点 | 对响应速度敏感的交互或 API 转发 |
| `round_robin` | 按筛选维度（`airport\|protocol\|region`）独立维护原子游标依次轮询 | 多 Worker 均匀分摊各端口与出口 IP |
| `random` | 从满足条件的候选集中无放回均匀随机抽取 | 爬虫随机切换出口 IP |
| `sticky` | 基于 `SHA256(session_key + ":" + port)`（Rendezvous Hashing）选取最小哈希端点 | 需要多步请求保持同一出口 IP 的登录态 / AI Agent 会话 |

### 3.2 内置地区推断字典（`region`）

查询参数 `region` 支持传入下列**标准两字母码**或**对应中文地名**：

| 标准码 | 自动识别关键词 / 旗帜示例 |
| :--- | :--- |
| `HK` | `🇭🇰`、香港、`hong kong`、`hk` |
| `TW` | `🇹🇼`、台湾、台灣、台北、`taiwan`、`tw` |
| `JP` | `🇯🇵`、日本、东京、大阪、`japan`、`tokyo`、`osaka`、`jp` |
| `SG` | `🇸🇬`、新加坡、狮城、`singapore`、`sg` |
| `US` | `🇺🇸`、美国、洛杉矶、硅谷、圣何塞、西雅图、纽约、`united states`、`us`、`usa` |
| `UK` | `🇬🇧`、英国、伦敦、`united kingdom`、`london`、`uk`、`gb` |
| `DE` | `🇩🇪`、德国、法兰克福、`germany`、`frankfurt`、`de` |
| `KR` | `🇰🇷`、韩国、首尔、`korea`、`seoul`、`kr` |
| `FR` / `NL` / `CA` / `AU` / `IN` / `TR` / `RU` / `VN` / `TH` / `MY` / `PH` / `BR` / `AR` / `CH` | 对应国旗、中英文国家/主要城市名与标准两字母缩写 |

### 3.3 公告伪节点过滤关键词（`exclude_notice=true`）

默认过滤端点展示名称包含以下任一子串的条目：`剩余`、`流量`、`到期`、`过期`、`重置`、`官网`、`网址`、`回家页`、`套餐`、`续费`、`失联`、`通知`、`公告`、`更新订阅`。如需保留全部条目，请显式传递 `exclude_notice=false`。
