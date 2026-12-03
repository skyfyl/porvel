# syntax=docker/dockerfile:1.7

# ==============================================================================
# Stage 1: Build Frontend Static Assets
# ==============================================================================
FROM node:22-alpine AS frontend-builder

WORKDIR /app/frontend

COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci

COPY frontend/ ./
RUN npm run build

# ==============================================================================
# Stage 2: Build Porvel Rust Server with Embedded Frontend
# ==============================================================================
FROM rust:1.91-bookworm AS backend-builder

WORKDIR /app/backend

# Copy frontend dist to ../frontend/dist so rust-embed resolves it at compile time
COPY --from=frontend-builder /app/frontend/dist /app/frontend/dist

# Pre-build dependency cache layer
COPY backend/Cargo.toml backend/Cargo.lock ./
RUN mkdir -p src && echo "fn main() {}" > src/main.rs && touch src/lib.rs \
    && cargo build --release --features embed-frontend || true

# Copy full backend source and compile release binary
RUN rm -rf src
COPY backend/src ./src
RUN touch src/main.rs src/lib.rs \
    && cargo build --release --features embed-frontend \
    && mkdir -p /out \
    && if [ -f target/release/porvel-server ]; then \
         cp target/release/porvel-server /out/porvel-server; \
       else \
         cp target/release/sub-proxy-server /out/porvel-server; \
       fi \
    && strip /out/porvel-server

# ==============================================================================
# Stage 3: Minimal Runtime Image (Porvel + Arch-Matched MetaCubeX/mihomo)
# ==============================================================================
FROM debian:bookworm-slim AS runtime

ARG TARGETARCH
ARG MIHOMO_VERSION=v1.19.34

LABEL org.opencontainers.image.title="Porvel" \
      org.opencontainers.image.description="Self-Hosted Multi-Upstream Proxy Pool Gateway & Control Plane" \
      org.opencontainers.image.licenses="Apache-2.0 AND GPL-3.0-only" \
      org.opencontainers.image.source="https://github.com/skyfyl/porvel"

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gzip \
    && rm -rf /var/lib/apt/lists/*

# Download official arch-matched MetaCubeX/mihomo binary (independent child process, GPL-3.0)
RUN set -eux; \
    case "${TARGETARCH}" in \
      amd64) MIHOMO_ARCH="amd64" ;; \
      arm64) MIHOMO_ARCH="arm64" ;; \
      *) echo "Unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    MIHOMO_URL="https://github.com/MetaCubeX/mihomo/releases/download/${MIHOMO_VERSION}/mihomo-linux-${MIHOMO_ARCH}-${MIHOMO_VERSION}.gz"; \
    curl -fsSL "${MIHOMO_URL}" -o /tmp/mihomo.gz; \
    gunzip /tmp/mihomo.gz; \
    mv /tmp/mihomo /usr/local/bin/mihomo; \
    chmod 0755 /usr/local/bin/mihomo; \
    /usr/local/bin/mihomo -v

COPY --from=backend-builder /out/porvel-server /usr/local/bin/porvel-server
COPY LICENSE /usr/share/licenses/porvel/LICENSE
COPY THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt /usr/share/licenses/porvel/THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt

RUN mkdir -p /data && chmod 0700 /data

ENV PORVEL_DATA_DIR=/data \
    PORVEL_BIND_ADDR=0.0.0.0:8765 \
    PORVEL_EXT_BIND_ADDR=0.0.0.0:8766 \
    PORVEL_MIHOMO_BIN=/usr/local/bin/mihomo \
    RUST_LOG=info

VOLUME ["/data"]

# 8765: Web UI & Admin Control Plane
# 8766: External Proxy Pool API (/ext/v1)
# 20000-30999: Allocated Mixed (HTTP + SOCKS5) proxy & group ports
EXPOSE 8765 8766

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8765/healthz || exit 1

WORKDIR /data
ENTRYPOINT ["/usr/local/bin/porvel-server"]
