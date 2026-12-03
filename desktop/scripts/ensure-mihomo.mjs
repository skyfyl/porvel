#!/usr/bin/env node
/**
 * Cross-platform pre-build guard for Tauri v2.
 * Ensures the arch-matched Mihomo sidecar binary and MIHOMO-GPL-3.0.txt are staged
 * under desktop/src-tauri/ before `tauri build` or `tauri dev` runs.
 */
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const desktopDir = path.resolve(scriptDir, "..");

function detectTargetTriple() {
  if (process.env.TAURI_ENV_TARGET_TRIPLE) {
    return process.env.TAURI_ENV_TARGET_TRIPLE.trim();
  }
  if (process.env.TARGET_TRIPLE) {
    return process.env.TARGET_TRIPLE.trim();
  }
  try {
    const out = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
    const match = out.match(/^host:\s*(\S+)/m);
    if (match) return match[1];
  } catch {
    // Fallback to Node platform/arch mapping
  }
  const key = `${process.platform}:${process.arch}`;
  const map = {
    "darwin:arm64": "aarch64-apple-darwin",
    "darwin:x64": "x86_64-apple-darwin",
    "linux:x64": "x86_64-unknown-linux-gnu",
    "linux:arm64": "aarch64-unknown-linux-gnu",
    "win32:x64": "x86_64-pc-windows-msvc",
    "win32:arm64": "aarch64-pc-windows-msvc",
  };
  if (map[key]) return map[key];
  throw new Error(`Unsupported platform/arch: ${key}`);
}

const targetTriple = detectTargetTriple();
const ext = targetTriple.includes("windows") ? ".exe" : "";
const expectedBin = path.join(
  desktopDir,
  "src-tauri",
  "binaries",
  `mihomo-${targetTriple}${ext}`
);
const expectedLicense = path.join(
  desktopDir,
  "src-tauri",
  "resources",
  "THIRD_PARTY_LICENSES",
  "MIHOMO-GPL-3.0.txt"
);

if (existsSync(expectedBin) && existsSync(expectedLicense)) {
  console.log(`[ensure-mihomo] Already staged: ${expectedBin}`);
  process.exit(0);
}

console.log(`[ensure-mihomo] Staging Mihomo sidecar for ${targetTriple}...`);
if (process.platform === "win32") {
  execFileSync(
    "powershell",
    [
      "-NoProfile",
      "-ExecutionPolicy",
      "Bypass",
      "-File",
      path.join(scriptDir, "prepare-mihomo.ps1"),
      "-TargetTriple",
      targetTriple,
    ],
    { stdio: "inherit" }
  );
} else {
  execFileSync("bash", [path.join(scriptDir, "prepare-mihomo.sh"), targetTriple], {
    stdio: "inherit",
  });
}
