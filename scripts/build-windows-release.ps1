# Purpose: build a local Windows x64 NSIS and reject an unverified installer.
# Inputs: verified release-sidecar staging, the repository's Tauri config and npm toolchain.
# Outputs: the new installer path and SHA-256 only after post-package verification.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    $target = 'x86_64-pc-windows-msvc'
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'src-tauri/target' }
    $dir = Join-Path $targetDir "$target/release/bundle/nsis"
    $config = Get-Content -LiteralPath 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json
    $name = '{0}_{1}_x64-setup.exe' -f $config.productName, $config.version
    $installer = Join-Path $dir $name
    $start = [DateTime]::UtcNow
    & npm.cmd run tauri -- build --config src-tauri/tauri.release.conf.json --target $target --ci --no-sign --bundles nsis -- --locked
    if ($LASTEXITCODE) { throw "Tauri failed: $LASTEXITCODE" }
    $actual = Get-Item -LiteralPath $installer
    if ($actual.LastWriteTimeUtc -lt $start.AddSeconds(-2)) { throw 'Refusing a stale installer.' }
    & (Join-Path $PSScriptRoot 'assert-nsis-rclone.ps1') -Installer $actual.FullName
    Get-FileHash -LiteralPath $actual.FullName -Algorithm SHA256
} finally { Pop-Location }
