# Porvel External Proxy API 对接文档

欢迎使用 **Porvel** 外部服务与程序专用代理 API 文档。本文档面向**无需阅读项目源码的外部开发者、自动化脚本、爬虫服务与 AI Agent 集成方**，提供完整、可直接落地的接口契约、多语言接入示例与 OpenAPI 3.1 规范。

---

## 1. 服务定位与架构边界

Porvel 将多上游源（静态 HTTP/SOCKS5 代理列表、订阅 URL、Sub-Store）中的每个活跃端点映射为一个独立的本地/局域网 **Mixed 代理端口**（同一端口同时支持 HTTP Proxy 与 SOCKS5），并在网络层将服务拆分为两个物理隔离的监听平面：

| 监听平面 | 默认监听地址 | 前缀 | 定位与受众 | 访问控制 |
| :--- | :--- | :--- | :--- | :--- |
| **外部代理 API（本文档主范围）** | `0.0.0.0:8766`（可由 `PORVEL_EXT_BIND_ADDR` 配置） | `/ext/v1` | 外部服务、爬虫、测试工具、AI Agent 动态获取/挑选代理端口并上报失效 | **免登录**，基于真实 TCP 源 IP/CIDR 白名单 + 全局开关 |
| **管理后台与控制 API** | `127.0.0.1:8765`（Docker 内为 `0.0.0.0:8765`，由 `PORVEL_BIND_ADDR` 配置） | `/api/v1` | 平台管理员配置上游源、同步端点、修改白名单、管理冷却端口 | 管理员登录（HttpOnly Cookie + `X-CSRF-Token` 或 Bearer Token） |
| **Mixed 代理数据端口** | `0.0.0.0:20000-29999`（可配置） | — | 实际代理转发流量入口（HTTP / SOCKS5） | 默认免密直连（可在管理后台随时开启账密认证） |

> **安全边界**：`8766` 端口物理上不挂载任何 `/api/v1/*` 管理接口或 Web UI，外部程序无法修改上游源配置、触发同步或获取上游代理端点密码、UUID、私钥及完整订阅 URL。

---

## 2. 能力概览与实现状态矩阵

| 模块 | 接口数量 | 实现状态 | 核心能力 |
| :--- | :---: | :--- | :--- |
| **健康探活与文档** | 3 | `Implemented` | `/healthz` 探活、`/ext/v1/openapi.json` 动态 OpenAPI 3.1、`/ext/v1/docs` 零 CDN 离线交互调试页 |
| **代理发现（Proxies）** | 2 | `Implemented` | 按上游源/协议/地区/关键词/延迟/健康状态多维筛选分页查询、单端口详情查询、按调用方自动适配本机或局域网/公网主机（支持 `PORVEL_PUBLIC_HOST`） |
| **智能选路与熔断（Proxy Pool）** | 4 | `Implemented` | `GET/POST /ext/v1/proxies/pick`（支持 `lowest_latency` / `round_robin` / `random` / `sticky` 4 种策略）、失效上报指数退避冷却、成功恢复上报 |
| **元数据与统计（Metadata）** | 2 | `Implemented` | 已启用上游源列表与各源可用/冷却统计、代理池全局协议与地区分布统计 |
| **管理端冷却运维（Admin Only）** | 2 | `Implemented` | 仅限管理端口 `:8765`：查看当前冷却端口列表、手动解除指定或全部端口冷却 |
| **Webhook 事件回调** | 0 | `Not Supported` | 当前版本不支持 Webhook / 异步回调推送 |
| **API Key / 公网鉴权** | 0 | `Proposed` | 当前版本面向可信局域网免登录接入；如需跨公网暴露，建议配合 VPN / 隧道或后续 Pro 版 API Key 鉴权 |

---

## 3. 环境与在线文档地址

| 环境 | Base URL（占位符） | 说明 |
| :--- | :--- | :--- |
| 本机调用（Loopback） | `http://127.0.0.1:8766` | 适用于与 Porvel 运行在同一台宿主机上的程序 |
| 局域网调用（LAN） | `http://<PORVEL_HOST>:8766`（例如 `http://192.168.1.100:8766`） | 适用于同一可信局域网内的其他设备/容器；需确保源 IP 在白名单内 |
| 离线交互式文档 | `http://<PORVEL_HOST>:8766/ext/v1/docs` | 零外部 CDN 依赖，纯局域网可直接打开调试 |
| 动态 OpenAPI 3.1 JSON | `http://<PORVEL_HOST>:8766/ext/v1/openapi.json` | 由后端编译期自动生成，与运行中代码 100% 同步 |

---

## 4. 文档导航

| 文档 | 内容说明 |
| :--- | :--- |
| [快速开始（Getting Started）](./getting-started.md) | 接入前置条件、环境变量配置、5 分钟跑通选路与代理访问 |
| [访问控制与安全（Authentication）](./authentication.md) | IP/CIDR 白名单机制、代理端口认证边界与安全最佳实践 |
| [API 接口参考（API Reference）](./api-reference.md) | 全部已实现接口的完整请求参数、响应示例、限流与错误码 |
| [数据模型与枚举（Data Models）](./data-models.md) | 公共信封、代理对象、地区码映射、公告过滤词与枚举定义 |
| [错误码手册（Error Codes）](./error-codes.md) | 统一错误格式、HTTP 状态码与业务错误码重试建议 |
| [集成指南（Integration Guide）](./integration-guide.md) | 爬虫/AI Agent 端到端对接流程、时序图、避障重试与代理绕过要点 |
| [cURL 示例](./examples/curl.md) | 可直接执行的命令行调用与代理连通性测试示例 |
| [JavaScript / TypeScript 示例](./examples/javascript.md) | 基于原生 `fetch` 的 TypeScript 客户端封装与自动容错示例 |
| [Python 示例](./examples/python.md) | 基于 `httpx` / `requests` 的代理池客户端（含 HTTP 与 SOCKS5 用法） |
| [OpenAPI 3.1 规范文件](./openapi.yaml) | 可直接导入 Swagger UI / Redoc / Postman / Apifox 的标准 YAML 规范 |
