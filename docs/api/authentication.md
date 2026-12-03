# 访问控制与安全规范（Authentication & Access Control）

本文档严格依据项目实际源码实现（[`backend/src/net_acl.rs`](../../backend/src/net_acl.rs)、[`backend/src/api/external.rs`](../../backend/src/api/external.rs)、[`backend/src/proxy_pool.rs`](../../backend/src/proxy_pool.rs)），说明外部代理 API 与代理端口的真实准入机制。

---

## 1. 外部代理 API（端口 `8766`）准入方式

**当前外部 API 不使用 API Key、JWT 或请求签名（免登录调用）**，采用 **双层网络与开关准入控制**：

1. **真实 TCP 源 IP / CIDR 白名单校验（全局中间件 `ip_whitelist_only_middleware`）**：
   - 作用于 `8766` 端口的**全部路径**（含 `/healthz`、`/ext/v1/docs`、`/ext/v1/openapi.json` 及 `/ext/v1/*`）。
   - 服务端直接从操作系统内核 TCP 连接（Axum `ConnectInfo<SocketAddr>`）获取真实源 IP，**完全忽略 `X-Forwarded-For`、`X-Real-IP`、`Forwarded` 等可伪造的 HTTP 请求头**。
   - 若底层双栈监听产生 IPv4-mapped IPv6 地址（如 `::ffff:192.168.1.50`），服务端会自动归一化为 IPv4（`192.168.1.50`）后再与白名单比对。
   - 未命中白名单时直接返回 `HTTP 403 Forbidden`（错误码 `IP_NOT_ALLOWED`）。
2. **外部 API 全局总开关（业务中间件 `ext_access_middleware`）**：
   - 作用于 `/ext/v1/proxies*`、`/ext/v1/airports`、`/ext/v1/stats` 全部业务接口。
   - 当管理员在后台关闭 `external_api_enabled` 时立即热生效，所有业务请求返回 `HTTP 403 Forbidden`（错误码 `EXTERNAL_API_DISABLED`）。

### 默认 IP / CIDR 白名单

| 网段 | 类型 | 说明 |
| :--- | :--- | :--- |
| `127.0.0.1/32` | IPv4 回环 | 本机程序调用 |
| `::1/128` | IPv6 回环 | 本机 IPv6 调用 |
| `10.0.0.0/8` | RFC 1918 私网 | 企业/局域网 A 类私网 |
| `172.16.0.0/12` | RFC 1918 私网 | Docker/局域网 B 类私网 |
| `192.168.0.0/16` | RFC 1918 私网 | 家庭/办公 C 类局域网 |
| `fc00::/7` | IPv6 ULA | IPv6 唯一本地地址 |
| `fe80::/10` | IPv6 Link-Local | IPv6 链路本地地址 |

> **硬性安全限制**：系统禁止在白名单中配置 `0.0.0.0/0` 或 `::/0` 全通网段，管理端提交此类规则会被直接拒绝（`400 WILDCARD_IP_WHITELIST_FORBIDDEN`）。

---

## 2. 请求准入与数据流转时序

```mermaid
sequenceDiagram
    participant C as 外部服务 / 脚本
    participant ACL as IP 白名单中间件 (8766)
    participant SW as 开关与限流检查
    participant API as External API Handler
    participant M as Mihomo Mixed Listener (20000-29999)

    C->>ACL: HTTP 请求 (TCP Peer IP = 192.168.1.50)
    Note over ACL: 提取内核 SocketAddr (忽略 X-Forwarded-For)<br/>归一化 ::ffff:x.x.x.x -> IPv4
    alt Peer IP 不在白名单
        ACL-->>C: 403 IP_NOT_ALLOWED
    else Peer IP 命中白名单
        ACL->>SW: 放行进入业务中间件
        alt external_api_enabled == false
            SW-->>C: 403 EXTERNAL_API_DISABLED
        else 上报类接口超 120次/分钟/IP
            SW-->>C: 429 RATE_LIMITED
        else 通过
            SW->>API: 执行代理查询 / 选路 / 上报
            API-->>C: 200 OK (含 http_proxy / socks5_proxy)
        end
    end

    C->>M: 通过返回的端口发起 HTTP / SOCKS5 代理请求
    alt proxy_auth_enabled == false (默认)
        M-->>C: 免密直连转发至目标上游端点
    else proxy_auth_enabled == true
        M-->>C: 校验代理用户名/密码 (未提供返回 HTTP 407 / SOCKS5 拒绝)
    end
```

---

## 3. 代理端口认证边界（`auth_required`）

外部 API 返回的每个代理对象均携带 `auth_required`（布尔值）字段：

| `proxy_auth_enabled`（系统设置） | `external_api_expose_proxy_credentials`（系统设置） | `auth_required` | `http_proxy` / `socks5_proxy` 格式 |
| :---: | :---: | :---: | :--- |
| `false`（当前默认） | 任意 | `false` | `http://<host>:<port>`、`socks5://<host>:<port>`（免密直连） |
| `true` | `false`（默认） | `true` | `http://<host>:<port>`（**不含密码**，调用方需通过带外安全渠道配置代理账密） |
| `true` | `true`（管理员显式开启） | `true` | `http://<user>:<pass>@<host>:<port>`（仅限极度可信内网使用） |

---

## 4. 限流与防滥用策略

| 接口范围 | 限流策略 | 超限响应 |
| :--- | :--- | :--- |
| `POST /ext/v1/proxies/{port}/report-failure`<br>`POST /ext/v1/proxies/{port}/report-success` | 按源 IP 固定 60 秒窗口限流：**120 次/分钟/IP** | `HTTP 429 Too Many Requests`（`error.code = "RATE_LIMITED"`） |
| `trigger_health_check=true` 异步探活 | 按端口号去重：**同端口 60 秒内最多触发 1 次**后台健康检测 | 不报错；响应中 `health_check_scheduled: false` |
| 查询与选路接口（`GET /ext/v1/proxies*` 等） | 暂无硬性 QPS 限流，但分页 `page_size` 上限 `300`，选路 `count` 上限 `20` | 自动钳制到合法区间 |

---

## 5. 管理平面认证说明（仅供参考，端口 `:8765`）

管理平面接口（`/api/v1/*`，含冷却端口查询与解封接口）支持以下两种管理员认证方式：
- **Bearer Token**：`Authorization: Bearer <bearer_token>`（通过 `POST /api/v1/auth/login` 获取，有效期 24 小时，存内存重启失效）。
- **HttpOnly Cookie + CSRF**：浏览器登录后自动携带 `porvel_session` Cookie，写请求必须同时携带 `X-CSRF-Token` 请求头（配合反向代理 HTTPS 时，`PORVEL_COOKIE_SECURE=auto` 会根据 `X-Forwarded-Proto: https` 自动附加 `Secure` 属性）。

---

## 6. 安全最佳实践

1. **严禁公网直接暴露 `8766` 与代理端口**：切勿在路由器或防火墙上将 `8766` 端口或 `20000-29999` 代理端口直接暴露到公网；管理面板如需公网访问，请使用 HTTPS 反向代理（如 Caddy）并开启强密码。
2. **按最小权限收紧白名单**：在共享办公局域网或访客 Wi-Fi 环境下，建议在管理后台将 `external_api_ip_whitelist` 从整个 `/16` 网段收紧到具体调用服务器 IP（例如 `127.0.0.1/32,192.168.1.50/32,192.168.1.51/32`）。
3. **跨网段接入方式**：如需远程跨网调用，优先通过 Tailscale / WireGuard VPN 或 SSH 端口转发隧道接入，而非放开公网监听。
4. **不在日志中打印含账密代理 URL**：若启用 `proxy_auth_enabled=true` 且内嵌凭据，调用方日志系统应对代理 URL 中的 `user:pass@` 做脱敏处理。
