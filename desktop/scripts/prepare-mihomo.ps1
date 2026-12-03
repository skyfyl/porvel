<#
.SYNOPSIS
  Stage the arch-matched MetaCubeX/mihomo sidecar binary and GPL-3.0 license
  for Tauri v2 bundling on Windows.

.PARAMETER TargetTriple
  Optional Rust target triple override (default: detected via rustc or x86_64-pc-windows-msvc).

.PARAMETER MihomoVersion
  MetaCubeX/mihomo release tag (default: v1.19.34).
#>
param(
  [string]$TargetTriple = $env:TARGET_TRIPLE,
  [string]$MihomoVersion = $(if ($env:MIHOMO_VERSION) { $env:MIHOMO_VERSION } else { "v1.19.34" })
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$DesktopDir = Split-Path -Parent $ScriptDir
$RepoRoot = Split-Path -Parent $DesktopDir

if (-not $TargetTriple) {
  $rustc = Get-Command rustc -ErrorAction SilentlyContinue
  if ($rustc) {
    $hostLine = (& rustc -vV | Select-String "^host:")
    if ($hostLine) {
      $TargetTriple = ($hostLine.ToString().Split(":")[1]).Trim()
    }
  }
}

if (-not $TargetTriple) {
  $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
  if ($arch -eq "Arm64") {
    $TargetTriple = "aarch64-pc-windows-msvc"
  } else {
    $TargetTriple = "x86_64-pc-windows-msvc"
  }
}

$BinDir = Join-Path $DesktopDir "src-tauri\binaries"
$ResLicenseDir = Join-Path $DesktopDir "src-tauri\resources\THIRD_PARTY_LICENSES"
$DestBin = Join-Path $BinDir "mihomo-$TargetTriple.exe"
$SrcLicense = Join-Path $RepoRoot "THIRD_PARTY_LICENSES\MIHOMO-GPL-3.0.txt"
$DestLicense = Join-Path $ResLicenseDir "MIHOMO-GPL-3.0.txt"

New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
New-Item -ItemType Directory -Force -Path $ResLicenseDir | Out-Null

# 1. Stage GPL-3.0 license notice for bundled Mihomo core
if (-not (Test-Path $SrcLicense)) {
  throw "Missing license file at $SrcLicense"
}
Copy-Item -Force $SrcLicense $DestLicense
Write-Host "[prepare-mihomo] Staged license -> $DestLicense"

# 2. Optional local binary override
if ($env:MIHOMO_LOCAL_BIN -and (Test-Path $env:MIHOMO_LOCAL_BIN) -and ($env:MIHOMO_FORCE_DOWNLOAD -ne "1")) {
  Copy-Item -Force $env:MIHOMO_LOCAL_BIN $DestBin
  Write-Host "[prepare-mihomo] Copied local mihomo ($env:MIHOMO_LOCAL_BIN) -> $DestBin"
  exit 0
}

# 3. Download official MetaCubeX/mihomo Windows zip
switch ($TargetTriple) {
  "x86_64-pc-windows-msvc"  { $Asset = "mihomo-windows-amd64-$MihomoVersion.zip" }
  "aarch64-pc-windows-msvc" { $Asset = "mihomo-windows-arm64-$MihomoVersion.zip" }
  default { throw "Unsupported Windows target triple: $TargetTriple" }
}

$DownloadUrl = "https://github.com/MetaCubeX/mihomo/releases/download/$MihomoVersion/$Asset"
$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("porvel-mihomo-" + [System.Guid]::NewGuid().ToString("N"))
$ZipPath = Join-Path $TmpDir $Asset

New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
try {
  Write-Host "[prepare-mihomo] Downloading $DownloadUrl ..."
  Invoke-WebRequest -Uri $DownloadUrl -OutFile $ZipPath -UseBasicParsing
  Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
  $Exe = Get-ChildItem -Path $TmpDir -Filter "*.exe" -Recurse | Select-Object -First 1
  if (-not $Exe) {
    throw "No .exe binary found inside $Asset"
  }
  Copy-Item -Force $Exe.FullName $DestBin
  Write-Host "[prepare-mihomo] Staged sidecar -> $DestBin"
} finally {
  Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
