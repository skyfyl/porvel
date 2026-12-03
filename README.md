<div align="center">

# Porvel

**Self-Hosted Multi-Upstream Proxy Pool Gateway & Control Plane**

Turn heterogeneous upstream proxy lists and subscriptions into stable, isolated local/LAN Mixed (HTTP + SOCKS5) ports with automatic failover, circuit-breaking pool APIs, and real-time connection auditing.

[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-2e5fa8.svg)](./LICENSE)
[![Rust](https://img.shields.io/badge/Backend-Rust_Axum_+_SQLite-d97706.svg)](./backend/Cargo.toml)
[![Docker Multi-Arch](https://img.shields.io/badge/Docker-amd64_%7C_arm64-0ea5e9.svg)](./Dockerfile)
[![Live Demo](https://img.shields.io/badge/Live_Demo-Try_in_Browser-19694f.svg)](https://demo.porvel.dev)

**English** · [简体中文](./README.zh-CN.md) · [External API Docs](./docs/api/README.md)

</div>

---

> **60-Second Interactive Preview**
>
> Try the full **Porvel** control plane right in your browser (4 skins × light/dark, EN/中文, simulated endpoints, proxy groups, and live connections — zero backend required):
> **[Launch Live Interactive Demo →](https://demo.porvel.dev)** *(or build locally via `cd frontend && npm run build:demo`)*
>
> <!-- Replace with recorded 60s UI walkthrough GIF / MP4 on release -->
> `![Porvel Control Plane Walkthrough](./docs/assets/porvel-demo-preview.gif)`

---

## Quickstart (3 First-Class Ways to Run Porvel)

Choose whichever fits your workflow — **no Docker required** on desktop or local machines, and **single-volume Docker** on servers/NAS.

### Option 1: Desktop App (macOS / Windows / Linux — No Docker, System Tray)

Download the native **Porvel Desktop** installer (`.dmg` for macOS Apple Silicon/Intel, `.msi`/`.exe` for Windows, `.AppImage`/`.deb` for Linux) from [GitHub Releases](https://github.com/skyfyl/porvel/releases).

- Runs completely standalone with an embedded Rust server, bundled `mihomo` runtime, system tray / menu bar controls, close-to-tray background operation, and automatic free-port selection if `:8765` / `:19090` are already in use.
- **macOS unsigned build note**: Until Apple Developer ID notarization is enabled on release builds, clear the quarantine attribute once after dragging `Porvel.app` into `/Applications`:
  ```bash
  xattr -cr /Applications/Porvel.app
  ```
- **Build Desktop locally from source**:
  ```bash
  cd frontend && npm ci && npm run build
  cd ../desktop && ./scripts/prepare-mihomo.sh && npm install && npm run tauri build
  ```

### Option 2: Docker Compose (Recommended for Servers & NAS)

Deploy Porvel with a single persistent `/data` volume (bundles embedded Web UI, Rust control plane, SQLite, and arch-matched `mihomo` runtime):

```bash
curl -fsSLO https://raw.githubusercontent.com/skyfyl/porvel/main/docker-compose.yml
docker compose up -d
```

> **Networking tip**: The default [docker-compose.yml](./docker-compose.yml) uses Bridge mode mapping `20000-20099` (ideal for macOS/Windows Docker Desktop). On **Linux servers** with 100+ endpoints, uncomment `network_mode: host` for zero-overhead full port range binding.
>
> **Need automatic HTTPS?** Use [docker-compose.caddy.yml](./docker-compose.caddy.yml) + [Caddyfile.example](./Caddyfile.example) for zero-config Let's Encrypt TLS with `PORVEL_COOKIE_SECURE=auto`.

### Option 3: Standalone Native Binary (`porvel` CLI — No Docker)

Download the single self-contained `porvel` release binary (embedded Web UI included) from [GitHub Releases](https://github.com/skyfyl/porvel/releases), or build it locally with `cargo build --release --bin porvel --features embed-frontend`:

```bash
# Ensure mihomo is in PATH (or set PORVEL_MIHOMO_BIN=/path/to/mihomo)
PORVEL_DATA_DIR=~/.porvel ./porvel
```

---

### First-Run 3-Step Setup Wizard

Open **`http://localhost:8765`** (or the native Desktop window) and complete setup directly in the UI:
1. **Create Admin Account** — set your username & strong password directly in the browser (no digging through container logs).
2. **Connect Your First Upstream** — paste a **Static HTTP/SOCKS5 Proxy List** (`.txt`/`.csv` supported) or enter a **Subscription URL**.
3. **Copy & Test Your First Stable Port** — get a ready-to-use Mixed port (`HTTP` + `SOCKS5`) and verify connectivity inline.

```bash
# HTTP Proxy
curl -x http://127.0.0.1:20001 https://api.ipify.org

# SOCKS5 Proxy (same port!)
curl --socks5-hostname 127.0.0.1:20001 https://api.ipify.org
```

---

## Why Porvel?

| Capability | What Porvel Does |
| :--- | :--- |
| **Strict Isolation & Stable Mixed Ports** | Every upstream provider is isolated with zero cross-provider deduplication. Each active endpoint keeps a deterministic, stable TCP port (`20000–29999`) serving **both HTTP Proxy and SOCKS5** simultaneously. |
| **Static HTTP/SOCKS5 Lists + Multi-Protocol Feeds** | Paste or upload `.txt`/`.csv` lists from commercial residential/ISP/datacenter providers (`http://`, `https://`, `socks5://`, `host:port:user:pass`, `user:pass@host:port`, `host:port` with `#remark`), or sync YAML/Base64/Sub-Store feeds into the exact same pipeline. |
| **Two-Phase Validation, Bisect Isolation & Rollback** | Before every reload, Porvel validates schema, port conflicts, and runs `mihomo -t`. Faulty endpoints are automatically **bisect-isolated** as `INCOMPATIBLE` instead of breaking the whole pool; failed reloads roll back cleanly. |
| **Dynamic Proxy Groups** | Build rule-driven groups (`url-test`, `fallback`, `load-balance`, `select`) filtered by upstream, region, protocol, or regex — each bound to its own fixed Mixed port (`30000–30999`). |
| **OpenAPI 3.1 Proxy Pool API + Circuit Breaker** | A physically isolated control plane (`:8766`, `/ext/v1`) lets crawlers, QA pipelines, and AI agents pick proxies (`lowest_latency`, `round_robin`, `random`, `sticky` Rendezvous Hashing) and report failures with exponential-backoff cooldowns. |
| **Real-Time & Persistent Connection Auditing** | Monitor live active TCP/UDP sessions, bandwidth rates, and target hosts, plus query historical connection logs persisted in SQLite (`WAL` mode) with one-click connection termination. |
| **Operate-Grade Console (4 Skins × 2 Modes, EN / 中文)** | Keyboard-first (`⌘K` command palette), 4 WCAG-AA skins (`Nordic`, `Vercel`, `Emerald`, `Indigo`) in light/dark mode, and instant English / Chinese switching. |

---

## Architecture Overview

```text
                        ┌──────────────────────────────────────────────┐
  Browser / Admin ─────▶│  :8765  Web UI (Embedded) + /api/v1 Control  │
                        │         HttpOnly Cookie + CSRF / Bearer Auth │
                        ├──────────────────────────────────────────────┤
  Scripts / Crawlers ──▶│  :8766  External Proxy Pool API (/ext/v1)    │
  & AI Agents           │         Kernel TCP IP/CIDR Allowlist Only    │
                        └──────────────────────┬───────────────────────┘
                                               │ Validated YAML + Hot-Reload
                                               ▼
  Clients (HTTP/SOCKS5) ──▶ :20000-30999  Independent Mihomo Child Process
                            (Fixed Mixed Ports per Endpoint & Proxy Group)
```

---

## Configuration (Environment Variables)

All `PORVEL_*` environment variables are supported (legacy `SUB_PROXY_*` prefixes remain accepted as fallback for seamless upgrades):

| Variable | Default | Description |
| :--- | :--- | :--- |
| `PORVEL_DATA_DIR` | `./runtime` (`/data` in Docker) | Persistent data directory (SQLite DB, `secrets.json`, Mihomo configs, backups, logs) |
| `PORVEL_BIND_ADDR` | `127.0.0.1:8765` (`0.0.0.0:8765` in Docker) | Web UI & Admin Control API listen address |
| `PORVEL_EXT_BIND_ADDR` | `0.0.0.0:8766` | External Proxy Pool API listen address |
| `PORVEL_PUBLIC_HOST` | Auto-detected LAN IP | Explicit host/IP shown in copyable proxy URLs & `/ext/v1` responses (recommended for Docker Bridge / NAT) |
| `PORVEL_ADMIN_PASSWORD` | *(unset → Setup Wizard)* | Pre-seed initial admin password for headless / CI deployments |
| `PORVEL_ALLOWED_ORIGINS` | Localhost defaults | Comma-separated extra CORS origins (e.g., `https://porvel.example.com`) |
| `PORVEL_TRUST_PROXY` | `false` | Trust `X-Forwarded-Proto` from reverse proxies (Caddy / Nginx / Traefik) |
| `PORVEL_COOKIE_SECURE` | `auto` | Cookie `Secure` attribute policy: `auto` (tracks HTTPS / `X-Forwarded-Proto`), `true`, or `false` |
| `PORVEL_MIHOMO_BIN` | Auto-detected | Path to the `mihomo` binary |
| `PORVEL_MIHOMO_CONTROLLER_PORT` | `19090` | Internal loopback port for Mihomo REST controller |
| `PORVEL_FRONTEND_DIST` | `../frontend/dist` | Optional filesystem directory overriding embedded frontend assets |

---

## Compatible Commercial Upstream Providers

Porvel works with **any** standard HTTP/HTTPS/SOCKS5 proxy provider or subscription feed (Bring Your Own Proxies). The following compliant commercial residential, ISP, and datacenter providers export directly in formats supported by Porvel's **Static Proxy List** importer:

| Provider | Best For | Export Format Supported by Porvel | Link |
| :--- | :--- | :--- | :--- |
| **IPRoyal** | Pay-as-you-go residential & ISP proxies | `host:port:user:pass` / `http://` / `socks5://` | [Visit IPRoyal *(Affiliate Placeholder)*](https://porvel.dev/go/iproyal) |
| **Decodo** *(formerly Smartproxy)* | High-concurrency residential & mobile pools | `user:pass@host:port` / `http://` | [Visit Decodo *(Affiliate Placeholder)*](https://porvel.dev/go/decodo) |
| **Oxylabs** | Enterprise ISP & datacenter scraping fleets | `http://user:pass@host:port` / `socks5h://` | [Visit Oxylabs *(Affiliate Placeholder)*](https://porvel.dev/go/oxylabs) |
| **Bright Data** | Global geo-targeted residential & static ISP | `http://user:pass@host:port` | [Visit Bright Data *(Affiliate Placeholder)*](https://porvel.dev/go/brightdata) |

> **Transparency Disclosure**: Links marked *Affiliate* are referral links. If you purchase upstream bandwidth through them, Porvel may earn a small commission at **zero extra cost to you** — helping fund open-source maintenance without locking core gateway features behind a paywall.

---

## Pro / Studio Roadmap & Feature Voting

Porvel Community Edition is **free and open-source (Apache-2.0)** for self-hosted single-node deployments. We are actively shaping optional **Porvel Pro / Studio** capabilities for teams and production scraping/agent infrastructure:

- Multi-user RBAC, scoped API Keys, and per-client quota / bandwidth metering
- Automated sticky-session rotation & geo-fencing rulesets
- Prometheus / OpenTelemetry metrics & Webhook alerts (Slack, Discord, PagerDuty)
- Multi-node cluster federation & centralized audit log export

**Help decide what ships first:**
- **Vote & propose features**: [GitHub Discussions — Roadmap & Feature Voting](https://github.com/skyfyl/porvel/discussions)
- **Join Early Access**: [Porvel Pro / Studio Waitlist *(Early Access Form)*](https://porvel.dev/early-access)

---

## Build from Source

```bash
# 1. Run backend unit & integration tests (no frontend/dist required)
cd backend && cargo test

# 2. Build production frontend & static demo
cd ../frontend && npm ci && npm run build && npm run build:demo

# 3. Build single self-contained release binary (`porvel`) with embedded UI
cd ../backend && cargo build --release --bin porvel --features embed-frontend

# 4. (Optional) Build native Porvel Desktop app (.dmg / .msi / .AppImage)
cd ../desktop && ./scripts/prepare-mihomo.sh && npm install && npm run tauri build
```

---

## Compliance & BYOP Disclaimer

Porvel is a **Bring Your Own Proxies (BYOP)** network gateway and proxy-pool management tool intended for legitimate software engineering, localization QA, security research, authorized data collection, and infrastructure routing. Porvel **does not** provide, resell, or bundle any upstream proxy servers or network access. Users are solely responsible for ensuring that their upstream proxy sources and usage comply with all applicable local laws, regulations, and target service terms of service.

---

## License & Third-Party Notice

- **Porvel** is licensed under the **[Apache License 2.0](./LICENSE)**.
- **MetaCubeX/mihomo** is licensed under the **[GNU General Public License v3.0](./THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt)** (`https://github.com/MetaCubeX/mihomo`). Porvel executes `mihomo` strictly as an independent, unmodified external child process over OS process boundaries and local YAML/REST interfaces without linking against its source code. Full license text and upstream attribution are bundled in `THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt` and inside every published container image at `/usr/share/licenses/porvel/`.
