#!/usr/bin/env bash
set -euo pipefail

# Stage the arch-matched MetaCubeX/mihomo sidecar binary and GPL-3.0 license
# for Tauri v2 bundling.
#
# Usage:
#   ./scripts/prepare-mihomo.sh [target-triple]
#
# Environment variables:
#   MIHOMO_VERSION         Default: v1.19.34
#   TARGET_TRIPLE          Optional Rust target triple override (e.g. x86_64-apple-darwin)
#   MIHOMO_LOCAL_BIN       Optional path to a local mihomo binary to copy directly
#   MIHOMO_FORCE_DOWNLOAD  Set to 1 to always download from GitHub Releases

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${DESKTOP_DIR}/.." && pwd)"

MIHOMO_VERSION="${MIHOMO_VERSION:-v1.19.34}"

detect_host_triple() {
  if command -v rustc >/dev/null 2>&1; then
    rustc -vV | awk '/^host:/ { print $2 }'
    return 0
  fi

  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  case "${os}:${arch}" in
    Darwin:arm64|Darwin:aarch64) echo "aarch64-apple-darwin" ;;
    Darwin:x86_64)               echo "x86_64-apple-darwin" ;;
    Linux:x86_64)                echo "x86_64-unknown-linux-gnu" ;;
    Linux:aarch64|Linux:arm64)   echo "aarch64-unknown-linux-gnu" ;;
    *)
      echo "Unsupported host platform: ${os}/${arch}" >&2
      return 1
      ;;
  esac
}

HOST_TRIPLE="$(detect_host_triple)"
TARGET_TRIPLE="${1:-${TARGET_TRIPLE:-${HOST_TRIPLE}}}"

BIN_DIR="${DESKTOP_DIR}/src-tauri/binaries"
RES_LICENSE_DIR="${DESKTOP_DIR}/src-tauri/resources/THIRD_PARTY_LICENSES"
DEST_BIN="${BIN_DIR}/mihomo-${TARGET_TRIPLE}"
SRC_LICENSE="${REPO_ROOT}/THIRD_PARTY_LICENSES/MIHOMO-GPL-3.0.txt"
DEST_LICENSE="${RES_LICENSE_DIR}/MIHOMO-GPL-3.0.txt"

mkdir -p "${BIN_DIR}" "${RES_LICENSE_DIR}"

# 1. Stage GPL-3.0 license notice for bundled Mihomo core
if [[ ! -f "${SRC_LICENSE}" ]]; then
  echo "ERROR: Missing license file at ${SRC_LICENSE}" >&2
  exit 1
fi
cp "${SRC_LICENSE}" "${DEST_LICENSE}"
echo "[prepare-mihomo] Staged license -> ${DEST_LICENSE}"

# 2. Try local binary when explicitly provided or when targeting the host machine
if [[ "${MIHOMO_FORCE_DOWNLOAD:-0}" != "1" ]]; then
  LOCAL_CANDIDATE="${MIHOMO_LOCAL_BIN:-}"
  if [[ -z "${LOCAL_CANDIDATE}" && "${TARGET_TRIPLE}" == "${HOST_TRIPLE}" ]]; then
    if [[ -x "/opt/homebrew/bin/mihomo" ]]; then
      LOCAL_CANDIDATE="/opt/homebrew/bin/mihomo"
    elif command -v mihomo >/dev/null 2>&1; then
      LOCAL_CANDIDATE="$(command -v mihomo)"
    fi
  fi

  if [[ -n "${LOCAL_CANDIDATE}" && -x "${LOCAL_CANDIDATE}" ]]; then
    cp "${LOCAL_CANDIDATE}" "${DEST_BIN}"
    chmod 0755 "${DEST_BIN}"
    echo "[prepare-mihomo] Copied local mihomo (${LOCAL_CANDIDATE}) -> ${DEST_BIN}"
    if [[ "${TARGET_TRIPLE}" == "${HOST_TRIPLE}" ]]; then
      "${DEST_BIN}" -v || true
    fi
    exit 0
  fi
fi

# 3. Download official arch-matched MetaCubeX/mihomo binary from GitHub Releases
case "${TARGET_TRIPLE}" in
  aarch64-apple-darwin)
    ASSET="mihomo-darwin-arm64-${MIHOMO_VERSION}.gz"
    ;;
  x86_64-apple-darwin)
    ASSET="mihomo-darwin-amd64-${MIHOMO_VERSION}.gz"
    ;;
  x86_64-unknown-linux-gnu)
    ASSET="mihomo-linux-amd64-${MIHOMO_VERSION}.gz"
    ;;
  aarch64-unknown-linux-gnu)
    ASSET="mihomo-linux-arm64-${MIHOMO_VERSION}.gz"
    ;;
  *)
    echo "ERROR: Unsupported target triple for prepare-mihomo.sh: ${TARGET_TRIPLE}" >&2
    exit 1
    ;;
esac

DOWNLOAD_URL="https://github.com/MetaCubeX/mihomo/releases/download/${MIHOMO_VERSION}/${ASSET}"
TMP_GZ="$(mktemp "${TMPDIR:-/tmp}/mihomo.XXXXXX.gz")"
trap 'rm -f "${TMP_GZ}"' EXIT

echo "[prepare-mihomo] Downloading ${DOWNLOAD_URL} ..."
curl -fsSL --retry 3 --retry-delay 2 "${DOWNLOAD_URL}" -o "${TMP_GZ}"
gzip -dc "${TMP_GZ}" > "${DEST_BIN}"
chmod 0755 "${DEST_BIN}"
echo "[prepare-mihomo] Staged sidecar -> ${DEST_BIN}"

if [[ "${TARGET_TRIPLE}" == "${HOST_TRIPLE}" ]]; then
  "${DEST_BIN}" -v || true
fi
