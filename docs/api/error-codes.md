# 错误码与异常处理规范（Error Codes）

本文档说明 Porvel 外部代理 API 的统一错误响应结构、HTTP 状态码语义及所有业务错误码的建议处理方式，代码依据为 [`backend/src/error.rs`](../../backend/src/error.rs)、[`backend/src/proxy_pool.rs`](../../backend/src/proxy_pool.rs) 与 [`backend/src/api/external.rs`](../../backend/src/api/external.rs)。

---

## 1. 统一错误响应结构

所有失败响应（`4xx` / `5xx`）均返回 JSON 格式：

```json
{
  "data": null,
  "meta": {
    "request_id": "req_4b2a9d1c7e8f40129abcdef012345678"
  },
  "error": {
    "code": "NO_PROXY_AVAILABLE",
    "message": "当前筛选条件下暂无可用代理端点",
    "details": {
      "cooldown_count": 3,
      "earliest_recovery_at": "2026-11-28T05:26:00Z"
    }
  }
}
```

| 字段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `data` | `null` | 错误响应中恒为 `null` |
| `meta.request_id` | `string` | 本次请求的唯一追踪 ID，反馈给管理员排障时请附带此字段 |
| `error.code` | `string` | 稳定的大写蛇形机器可读错误码，程序逻辑应基于 `code` 而非 `message` 分支判断 |
| `error.message` | `string` | 面向开发者的可读错误说明 |
| `error.details` | `object` | 结构化附加排障信息（无附加信息时为空对象 `{}`） |

---

## 2. HTTP 状态码约定

| HTTP 状态码 | 语义说明 | 是否建议重试 |
| :---: | :--- | :--- |
| `200 OK` | 请求成功 | — |
| `400 Bad Request` | 查询参数或 JSON Body 非法（如未知策略、缺少 `session_key`） | **否**，需修正请求参数 |
| `403 Forbidden` | 来源 IP 不在白名单，或外部 API 开关已关闭 | **否**，需管理员调整白名单或开关 |
| `404 Not Found` | 路由不存在（含尝试通过 8766 访问管理路径）或目标端口不存在/未激活 | **否**，应重新拉取代理列表 |
| `429 Too Many Requests` | 失效/成功上报触发单 IP 限流（120 次/分钟） | **是**，延迟退避后再上报 |
| `500 Internal Server Error` | 服务端内部错误或 SQLite 访问异常 | **有限重试**（指数退避 1~2 次） |
| `503 Service Unavailable` | 当前筛选条件下无可用代理（常见于全部端点进入冷却期） | **是**，可等待 `earliest_recovery_at` 或放宽筛选条件重试 |

---

## 3. 业务错误码对照表

| 业务错误码 `error.code` | HTTP 状态码 | 含义 | 常见触发原因 | 建议处理方式 |
| :--- | :---: | :--- | :--- | :--- |
| `INVALID_STRATEGY` | `400` | 选路策略非法 | `strategy` 不是 `lowest_latency` / `round_robin` / `random` / `sticky` 之一 | 修正 `strategy` 参数 |
| `INVALID_PARAM` | `400` | 请求参数缺失或非法 | `strategy=sticky` 时未提供非空 `session_key` | 补齐必填参数 |
| `IP_NOT_ALLOWED` | `403` | 来源 IP 被拒绝 | 调用方真实 TCP 源 IP 未命中 `external_api_ip_whitelist` | 联系管理员将客户端 IP/CIDR 加入白名单；确认未绕行外部代理 |
| `EXTERNAL_API_DISABLED` | `403` | 外部 API 已关闭 | 管理员在后台关闭了 `external_api_enabled` 开关 | 等待管理员重新开启，或降级直连 |
| `PORT_NOT_FOUND` | `404` | 代理端口不存在或未监听 | 端口已被回收、对应端点已被禁用或上游源已停用 | 重新调用 `/ext/v1/proxies/pick` 获取新端口 |
| `NOT_FOUND` | `404` | 路径不存在 | URL 拼写错误，或通过 `8766` 尝试访问 `/api/v1/*` 管理接口 | 检查 `/ext/v1/docs` 核对正确路径 |
| `RATE_LIMITED` | `429` | 上报频率超限 | 单源 IP 在 60 秒内调用 `report-failure` / `report-success` 超过 120 次（`details.limit_per_minute = 120`） | 检查外部程序是否存在死循环上报；合并/去重上报并退避等待 |
| `NO_PROXY_AVAILABLE` | `503` | 无可用代理端点 | 筛选条件过严（如某地区无端点或 `max_latency_ms` 过低），或符合条件的端点全部在冷却中 | 解析 `details.cooldown_count` 与 `details.earliest_recovery_at`：若为全池冷却，等待恢复或放宽 `region`/`max_latency_ms`；若长期为空，检查管理端同步状态 |
| `DATABASE_ERROR` | `500` | 数据库查询失败 | SQLite 瞬时锁忙或磁盘异常 | 指数退避重试 1~2 次，持续失败联系管理员 |
| `INTERNAL_ERROR` | `500` | 内部服务错误 | 非预期内部异常 | 记录 `meta.request_id` 并反馈管理员 |
