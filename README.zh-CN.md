<div align="center">

# Porvel

**自托管多上游代理池网关与控制平面（Self-Hosted Multi-Upstream Proxy Pool Gateway & Control Plane）**

将多来源的商业静态 HTTP/SOCKS5 代理列表与多协议订阅源，统一收敛为严格隔离、端口稳定的本地/局域网 **Mixed（HTTP + SOCKS5）代理端口池**，内置分组故障转移、OpenAPI 3.1 选路熔断与实时/历史连接审计。

[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-2e5fa8.svg)](./LICENSE)
[![Rust](https://img.shields.io/badge/Backend-Rust_Axum_+_SQLite-d97706.svg)](./backend/Cargo.toml)
[![Docker Multi-Arch](https://img.shields.io/badge/Docker-amd64_%7C_arm64-0ea5e9.svg)](./Dockerfile)
[![Live Demo](https://img.shields.io/badge/Live_Demo-在线交互体验-19694f.svg)](https://demo.porvel.dev)

[English](./README.md) · **简体中文** · [外部代理 API 文档](./docs/api/README.md)

</div>

---

> **60 秒在线交互体验（无需安装）**
>
> 直接在浏览器体验完整的 **Porvel** 控制台（4 套皮肤 × 浅/深色、中英双语、48 个模拟多地区端点、分组调度与动态实时连接，纯静态零后端）：
> **[立即打开在线 Demo →](https://demo.porvel.dev)** *（也可通过 `cd frontend && npm run build:demo` 本地构建）*
>
> <!-- 发版时替换为录制好的 60 秒控制台演示 GIF -->
> `![Porvel 控制台演示](./docs/assets/porvel-demo-preview.gif)`

---

## 快速启动（3 种开箱即用方式）

个人桌面可**零 Docker 原生运行**，服务器/NAS 可**单卷 Docker Compose 一键部署**，按需选择：

### 方式 1：桌面端应用（macOS / Windows / Linux — 无需 Docker，系统托盘常驻）

从 [GitHub Releases](https://github.com/skyfyl/porvel/releases) 下载原生 **Porvel Desktop** 安装包（macOS Apple Silicon / Intel `.dmg`、Windows `.msi`/`.exe`、Linux `.AppImage`/`.deb`）：

- 内置 Rust 控制平面与匹配架构的 `mihomo` 核心，开箱即用无需终端或 Docker；支持状态栏/托盘菜单、关闭窗口最小化到托盘保持代理常驻、开机自启，以及 `:8765` / `:19090` 被占用时自动避让空闲端口。
- **macOS 未签名提示**：在启用 Apple Developer ID 公证之前，将 `Porvel.app` 拖入 `/Applications` 后首次运行可执行一次去隔离属性命令：
  ```bash
  xattr -cr /Applications/Porvel.app
  ```
- **从源码本地打包桌面端**：
  ```bash
  cd frontend && npm ci && npm run build
  cd ../desktop && ./scripts/prepare-mihomo.sh && npm install && npm run tauri build
  ```

### 方式 2：Docker Compose（推荐用于服务器与 NAS）

仅需单个持久化卷 `./data:/data`（镜像已内嵌前端静态资源、Rust 后端单二进制及匹配架构的官方 `mihomo` 核心）：

```bash
curl -fsSLO https://raw.githubusercontent.com/skyfyl/porvel/main/docker-compose.yml
docker compose up -d
```

> **网络模式建议**：默认 [docker-compose.yml](./docker-compose.yml) 使用 Bridge 模式映射 `20000-20099` 端口段（适合 macOS / Windows Docker Desktop）。在 **Linux 服务器** 上运行百级以上端点池时，建议取消注释 `network_mode: host`，零代理损耗使用全部 `20000–30999` 端口段。
>
> **需要自动 HTTPS 反代？** 直接使用 [docker-compose.caddy.yml](./docker-compose.caddy.yml) + [Caddyfile.example](./Caddyfile.example)，自动申请 Let's Encrypt 证书并配合 `PORVEL_COOKIE_SECURE=auto` 启用安全 Cookie。

### 方式 3：独立原生二进制（`porvel` CLI — 无需 Docker）

从 [GitHub Releases](https://github.com/skyfyl/porvel/releases) 下载内嵌 Web 界面的单文件 `porvel` 可执行程序，或本地执行 `cargo build --release --bin porvel --features embed-frontend` 编译：

```bash
# 确保 mihomo 在 PATH 中（或通过 PORVEL_MIHOMO_BIN 指定路径）
PORVEL_DATA_DIR=~/.porvel ./porvel
```

---

### 首次启动 3 步引导向导

打开桌面端窗口或浏览器访问 **`http://localhost:8765`**，按向导即可完成全部初始化：
1. **创建管理员账号**：直接在界面设置用户名与强密码（无需翻查日志找随机密码）。
2. **接入首个上游源**：粘贴 **静态 HTTP/SOCKS5 代理列表**（支持 `.txt`/`.csv` 导入与实时格式预览）或填入 **订阅 URL**。
3. **拿走你的第一个稳定端口**：自动展示首个已分配 Mixed 端口（同时支持 HTTP 与 SOCKS5），支持页内一键连通性测试与命令复制。

```bash
# HTTP Proxy
curl -x http://127.0.0.1:20001 https://api.ipify.org

# SOCKS5 Proxy（同一端口双协议）
curl --socks5-hostname 127.0.0.1:20001 https://api.ipify.org
```

---

## 核心差异化能力

| 能力维度 | 详细特性 |
| :--- | :--- |
| **严格上游隔离 & 一端点一稳定 Mixed 端口** | 各上游源独立建档、跨源不去重；每个活跃端点拥有稳定的专属本地 TCP 端口（默认 `20000–29999`），同端口同时支持 **HTTP Proxy** 与 **SOCKS5**，并支持凭据认证与审计留痕。 |
| **静态 HTTP/SOCKS5 代理列表原生导入** | 支持主流商业住宅/ISP/机房代理商导出的全部 5 种格式（`http(s)://`、`socks5(h)://`、`host:port:user:pass`、`user:pass@host:port`、`host:port`，支持 `#备注` / `\|备注`），密码全程脱敏不回显，与订阅源共享同一分配与发布流水线。 |
| **两阶段校验、二分坏节点隔离 & 热重载回滚** | 发布前先做结构校验、端口冲突检测与 `mihomo -t` 试运行；遇到异常端点自动通过 **二分算法隔离** 标记为 `INCOMPATIBLE` 而非整池失败；热重载异常自动回滚上一版本。 |
| **动态代理分组调度** | 按上游源、地区、协议、正则关键词编排 `url-test` / `fallback` / `load-balance` / `select` 分组，每个分组同样分配独立固定 Mixed 端口（`30000–30999`）。 |
| **OpenAPI 3.1 外部代理池 API + 熔断冷却** | 独立监听平面 `:8766`（`/ext/v1`），基于内核 TCP 源 IP/CIDR 白名单准入；提供 `lowest_latency` / `round_robin` / `random` / `sticky`（Rendezvous Hashing）选路策略及指数退避失效冷却。 |
| **实时连接监控 & SQLite 持久化连接审计** | 实时观测活跃 TCP/UDP 会话、上下行速率与目标主机，支持一键断开单条/全部连接，并持久化记录历史连接日志以便检索审计。 |
| **高密度运维控制台（4 套皮肤 × 明暗双模，中英双语）** | 支持 `⌘K` 全局命令面板、`Nordic` / `Vercel` / `Emerald` / `Indigo` 4 套 WCAG AA 皮肤 × 浅/深色，顶栏一键无刷新切换中英文。 |

---

## 系统架构边界

```text
                        ┌──────────────────────────────────────────────┐
  浏览器 / 管理员 ──────▶│  :8765  内嵌 Web UI + /api/v1 管理控制平面    │
                        │         HttpOnly Cookie + CSRF / Bearer 认证 │
                        ├──────────────────────────────────────────────┤
  爬虫 / 自动化脚本 ────▶│  :8766  外部代理池 API（/ext/v1）             │
  与 AI Agent           │         仅内核真实 TCP 源 IP/CIDR 白名单准入   │
                        └──────────────────────┬───────────────────────┘
                                               │ 两阶段校验 YAML + 热重载
                                               ▼
  业务客户端 ───────────▶ :20000-30999  独立 Mihomo 子进程
  (HTTP / SOCKS5)         （每端点 / 每分组独立固定 Mixed 端口）
```

---

## 常用环境变量

全面支持 `PORVEL_*` 前缀环境变量，同时向下兼容历史 `SUB_PROXY_*` 前缀以便平滑升级：

| 环境变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `PORVEL_DATA_DIR` | `./runtime`（Docker 内 `/data`） | 持久化数据目录（SQLite、凭据文件、Mihomo 配置备份与日志） |
| `PORVEL_BIND_ADDR` | `127.0.0.1:8765`（Docker 内 `0.0.0.0:8765`） | Web 控制台与管理 API 监听地址 |
| `PORVEL_EXT_BIND_ADDR` | `0.0.0.0:8766` | 外部代理池 API 监听地址 |
| `PORVEL_PUBLIC_HOST` | 自动探测局域网 IP | 显式覆盖复制连接与外部 API 返回的主机地址（Docker Bridge / 云主机 NAT 推荐设置） |
| `PORVEL_ADMIN_PASSWORD` | *（留空进入 3 步向导）* | 预设初始管理员密码，用于无人值守 / CI 自动化部署 |
| `PORVEL_ALLOWED_ORIGINS` | 本地默认 Origin | 逗号分隔的额外 CORS 允许来源（如 `https://porvel.example.com`） |
| `PORVEL_TRUST_PROXY` | `false` | 是否信任反代透传的 `X-Forwarded-Proto` 请求头 |
| `PORVEL_COOKIE_SECURE` | `auto` | Cookie `Secure` 策略：`auto`（自动跟随 HTTPS 反代）、`true` 或 `false` |
| `PORVEL_MIHOMO_BIN` | 自动探测 | `mihomo` 可执行文件路径 |
| `PORVEL_MIHOMO_CONTROLLER_PORT` | `19090` | Mihomo 内部回环 REST Controller 端口 |
| `PORVEL_FRONTEND_DIST` | `../frontend/dist` | 可选外部静态资源目录（存在时优先于编译期内嵌资源） |

---

## 兼容商业上游代理商（实测格式支持）

Porvel 遵循 **BYOP（自带代理源）** 原则，兼容任意标准 HTTP/HTTPS/SOCKS5 商业代理商与订阅源。以下合规商业住宅、ISP 与机房代理商导出的列表均可直接粘贴进 Porvel 的 **静态代理列表（Static Proxy List）** 导入器：

| 服务商 | 适用场景 | Porvel 直接支持的导出格式 | 链接 |
| :--- | :--- | :--- | :--- |
| **IPRoyal** | 按量付费住宅代理 & 静态 ISP 代理 | `host:port:user:pass` / `http://` / `socks5://` | [访问 IPRoyal *（Affiliate 占位链接）*](https://porvel.dev/go/iproyal) |
| **Decodo** *（原 Smartproxy）* | 高并发住宅与移动代理池 | `user:pass@host:port` / `http://` | [访问 Decodo *（Affiliate 占位链接）*](https://porvel.dev/go/decodo) |
| **Oxylabs** | 企业级 ISP 与机房采集集群 | `http://user:pass@host:port` / `socks5h://` | [访问 Oxylabs *（Affiliate 占位链接）*](https://porvel.dev/go/oxylabs) |
| **Bright Data** | 全球细粒度地域住宅与静态 ISP | `http://user:pass@host:port` | [访问 Bright Data *（Affiliate 占位链接）*](https://porvel.dev/go/brightdata) |

> **透明推广声明**：标注 *Affiliate* 的链接为合作伙伴推广链接。若您通过这些链接选购上游代理流量，Porvel 可能会获得少量返佣，且**不会增加您的任何费用**——该收入用于长期支持开源核心版本维护。

---

## Pro / Studio 路线图与需求投票

Porvel 社区版基于 **Apache-2.0 永久开源免费**，满足个人与单机自托管全量需求。面向团队与生产级采集/Agent 基础设施的 **Porvel Pro / Studio** 正在规划以下增强能力：

- 多角色 RBAC 权限管理、精细化 API Key 鉴权与分客户端流量配额统计
- 自动化会话粘性轮换策略与地理围栏路由规则
- Prometheus / OpenTelemetry 指标导出与 Webhook 告警（Slack / Discord / 飞书 / 钉钉）
- 多节点集群纳管与集中式审计日志归档

**欢迎参与共建与投票：**
- **功能投票与建议**：[GitHub Discussions — Roadmap & 需求投票](https://github.com/skyfyl/porvel/discussions)
- **预约 Early Access**：[Porvel Pro / Studio 内测登记表 *（Early Access 占位链接）*](https://porvel.dev/early-access)

---

## 源码构建与本地测试

```bash
# 1. 运行后端单元与集成测试（无需预先构建 frontend/dist）
cd backend && cargo test

# 2. 构建生产前端与静态在线 Demo
cd ../frontend && npm ci && npm run build && npm run build:demo

# 3. 编译内嵌前端的单二进制 Release 版本（`porvel`）
cd ../backend && cargo build --release --bin porvel --features embed-frontend

# 4. （可选）构建原生 Porvel Desktop 桌面端安装包（.dmg / .msi / .AppImage）
cd ../desktop && ./scripts/prepare-mihomo.sh && npm install && npm run tauri build
```

---

## 合规与 BYOP 免责声明

Porvel 是一款 **Bring Your Own Proxies（自带代理源）** 的开源代理池网关与控制平面工具，面向软件工程开发、跨区域本地化测试、安全研究、合法授权的数据采集及内部网络路由场景。Porvel **不提供、不转售、不内置**任何上游代理节点或网络接入服务。使用者须自行确保所接入的上游代理来源及业务用途完全符合所在司法辖区的法律法规及目标服务的使用条款。

---

## 开源协议与第三方声明

- **Porvel** 本体采用 **[Apache License 2.0](./LICENSE)** 开源协议。
- **MetaCubeX/mihomo** 采用 **[GNU General Public License v3.0](./THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt)**（上游源码仓库：`https://github.com/MetaCubeX/mihomo`）。Porvel 严格以独立、未修改外部子进程的方式通过操作系统进程边界、磁盘配置文件与本地回环 REST API 调度 `mihomo`，未对其源码或库进行静态/动态链接。完整 GPL-3.0 协议与归属声明随仓库 `THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt` 及容器镜像 `/usr/share/licenses/porvel/` 一同分发。
