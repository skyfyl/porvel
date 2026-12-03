# 快速开始（Getting Started）

本指南帮助外部服务开发者在 **5 分钟内** 完成 Porvel 外部代理 API 接入，并通过返回的 Mixed 代理端口发起首次代理请求。

---

## 1. 接入前置条件

1. **网络连通**：调用方所在机器可直连运行 Porvel 的宿主机（Linux / Docker / macOS）TCP 端口 `8766`（外部 API）以及代理端口池（默认 `20000-29999`）。
2. **来源 IP 在白名单内**：
   - 默认 IP 白名单已自动放行本机回环（`127.0.0.1/32`、`::1/128`）以及标准局域网私网段（`10.0.0.0/8`、`172.16.0.0/12`、`192.168.0.0/16`、`fc00::/7`、`fe80::/10`）。
   - 若管理员收紧了白名单，需联系管理员在管理后台（`http://127.0.0.1:8765` -> **系统设置 -> 外部 API 与白名单**）将你的客户端 IP 加入允许列表。
3. **绕过本机系统代理（重要）**：
   - 如果调用方机器本身开启了全局代理软件，请求 `http://<PORVEL_HOST>:8766` 控制面 API 时务必**直连**（例如 `curl --noproxy '*'`、Python `httpx.Client(trust_env=False)`），避免控制面请求被误转发到其他代理而返回 `502`。

---

## 2. Base URL 与版本策略

- **外部 API Base URL**：`http://<PORVEL_HOST>:8766`
- **接口版本前缀**：`/ext/v1`（探活接口 `/healthz` 位于根路径）
- **请求/响应编码**：统一使用 `UTF-8` 与 `application/json`
- **时间格式**：统一使用 UTC ISO-8601 / RFC 3339（如 `2026-11-28T05:25:00Z`）

---

## 3. 五分钟跑通首个请求

### 步骤 1：设置环境变量

```bash
# 本机调用使用 127.0.0.1，局域网其他机器替换为 Porvel 宿主机的 LAN IP
export PORVEL_EXT_URL="http://192.168.1.100:8766"
```

### 步骤 2：验证服务可用性（`/healthz`）

```bash
curl -sS --noproxy '*' "${PORVEL_EXT_URL}/healthz"
```

预期返回：

```json
{
  "status": "ok",
  "external_api_enabled": true
}
```

> 若返回 `403 IP_NOT_ALLOWED`，说明当前客户端 IP 未在白名单内；若 `external_api_enabled` 为 `false`，请管理员在后台启用外部 API。

### 步骤 3：挑选一个低延迟代理（`/ext/v1/proxies/pick`）

```bash
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?region=HK&strategy=lowest_latency"
```

预期返回：

```json
{
  "data": {
    "strategy": "lowest_latency",
    "matched_pool_size": 18,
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
      "node_name": "HK-Direct-01",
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
      { "...同 proxy 字段..." }
    ]
  },
  "meta": {
    "request_id": "req_9a2f7f6c9a5e4b018c2e3f44b8910a12"
  },
  "error": null
}
```

> **自动主机适配**：接口会根据你的请求来源 IP 自动填写 `host`、`http_proxy` 与 `socks5_proxy`——从本机调用自动返回 `127.0.0.1`，从局域网调用自动返回 Porvel 宿主机的局域网 IP（或显式配置的 `PORVEL_PUBLIC_HOST`）。

### 步骤 4：直接使用返回的 HTTP / SOCKS5 代理端口

```bash
# HTTP Proxy 测试
curl -sS -o /dev/null -w "HTTP=%{http_code}\n" \
  -x "http://192.168.1.100:20051" \
  "http://cp.cloudflare.com/generate_204"

# SOCKS5 Proxy 测试（同一端口）
curl -sS -o /dev/null -w "SOCKS5=%{http_code}\n" \
  --socks5-hostname "192.168.1.100:20051" \
  "http://cp.cloudflare.com/generate_204"
```

两者均返回 `204` 即代表代理链路正常打通。

### 步骤 5：遇到代理超时时上报失效并切换

```bash
# 上报 20051 失效（触发自动冷却，默认 60 秒起步）
curl -sS --noproxy '*' -X POST \
  "${PORVEL_EXT_URL}/ext/v1/proxies/20051/report-failure" \
  -H "Content-Type: application/json" \
  -d '{"reason":"connect_timeout","trigger_health_check":true}'

# 重新获取下一个可用香港代理（自动跳过冷却中的 20051）
curl -sS --noproxy '*' \
  "${PORVEL_EXT_URL}/ext/v1/proxies/pick?region=HK&exclude_ports=20051"
```

---

## 4. 常见问题排查

| 现象 | 可能原因 | 解决方法 |
| :--- | :--- | :--- |
| 请求 `8766` 返回 `502 Bad Gateway` | 客户端启用了系统 HTTP 代理，把局域网请求发给了代理软件 | 为控制面调用禁用系统代理（`--noproxy '*'` / `NO_PROXY` / `trust_env=False`） |
| 返回 `403 IP_NOT_ALLOWED` | 客户端源 IP 不在白名单内 | 管理员在后台将客户端 IP/CIDR 加入 `external_api_ip_whitelist` |
| 返回 `503 NO_PROXY_AVAILABLE` | 当前筛选条件无匹配节点，或匹配节点均处于冷却状态 | 查看 `error.details.earliest_recovery_at`，或放宽 `region`/`max_latency_ms` 条件 |
| `reachable_from_caller` 为 `false` | Mihomo Listener 仅绑定在 `127.0.0.1`，局域网设备无法直连代理端口 | 管理员在后台将 `listen_ip` 设为 `0.0.0.0` 或宿主机局域网 IP |
| `auth_required` 为 `true` 但 URL 无账密 | 管理员开启了代理端口账密认证且未允许外部 API 下发密码 | 从管理员处单独获取代理账密，或联系管理员决定是否开启 `external_api_expose_proxy_credentials` |
