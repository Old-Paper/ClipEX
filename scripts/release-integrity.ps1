# Purpose: validate every pinned resource before executing any staged media program.
# Inputs: audited lock, fixed resource mapping, and a flat directory of released bytes.
# Outputs: fail-closed SHA-256, inventory and configuration checks for build and installer gates.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$tauriRoot = Join-Path $PSScriptRoot '../src-tauri'
$mediaLock = Get-Content (Join-Path $tauriRoot 'media-sidecar.lock.json') -Raw | ConvertFrom-Json
$rcloneHash = 'ACD80683E23151E93BBE0D6FFA74D26E542EC510332F630BEECB9944F8D1A623'
$rcloneNoticeHash = '9266EAE9C6A441DE0F6847F19AC8F09B280D55612B079ECA03B3D49B822C1A71'

function Get-Sha256Hex([string]$Path) {
    # Tauri starts this script through a Windows PowerShell 5.1 grandchild of pwsh, so the
    # inherited PSModulePath leads with PowerShell 7's module roots. Utility then resolves to the
    # Core manifest and autoloading fails, which makes Get-FileHash a CommandNotFoundException.
    # Hashing through Cryptography needs no module, so the gate behaves the same under either shell.
    $algorithm = [Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $algorithm.ComputeHash([IO.File]::ReadAllBytes($Path))
    } finally {
        $algorithm.Dispose()
    }
    ([BitConverter]::ToString($bytes)).Replace('-', '')
}

function Assert-ReleaseHash([string]$File, [string]$Expected) {
    if ($Expected -notmatch '^[0-9a-f]{64}$') { throw "Invalid SHA-256 pin for $File" }
    $item = Get-Item -LiteralPath $File -Force
    if (($item -isnot [IO.FileInfo]) -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Not a regular payload file: $File"
    }
    $actual = Get-Sha256Hex $item.FullName
    if ($actual -ne $Expected) { throw "SHA-256 mismatch for $File : $actual (expected $Expected)" }
}

function Get-MediaNames {
    $names = @($mediaLock.files.PSObject.Properties.Name)
    foreach ($name in $names) {
        if ($name -cnotmatch '^[a-zA-Z0-9][a-zA-Z0-9_.+-]*$') { throw "Unsafe media lock name: $name" }
    }
    foreach ($required in @('ffmpeg.exe', 'ffprobe.exe', 'THIRD_PARTY_NOTICES.md', 'BUILD-CONFIG.txt')) {
        if ($required -cnotin $names) { throw "Missing required release pin: $required" }
    }
    $names
}

function Assert-MediaPayload([string]$Directory) {
    $directoryInfo = Get-Item -LiteralPath $Directory -Force
    if (!$directoryInfo.PSIsContainer -or ($directoryInfo.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Media payload must be an ordinary directory: $Directory"
    }
    $names = @(Get-MediaNames)
    $found = @(Get-ChildItem -LiteralPath $Directory -Force | ForEach-Object Name)
    if (@(Compare-Object $names $found -CaseSensitive).Count -ne 0) { throw 'Unexpected or missing media payload entry.' }
    foreach ($name in $names) { Assert-ReleaseHash (Join-Path $Directory $name) $mediaLock.files.$name }
    # Both tools and all their app-local dependencies have now been verified. Do not use the user's PATH.
    $configFile = Join-Path $Directory 'BUILD-CONFIG.txt'
    $expected = @(Get-Content -LiteralPath $configFile | Where-Object { $_ -match '^\s+--' } | ForEach-Object { $_.Trim() }) -join "`n"
    foreach ($name in @('ffmpeg.exe', 'ffprobe.exe')) {
        $exe = (Get-Item -LiteralPath (Join-Path $Directory $name)).FullName
        $saved = $ErrorActionPreference
        $savedPath = $env:PATH
        Push-Location -LiteralPath $Directory
        try {
            $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
            $ErrorActionPreference = 'Continue' # FFmpeg writes its banner to stderr even on success.
            $config = @(& $exe -hide_banner -buildconf 2>&1 | ForEach-Object { "$_" })
            $code = $LASTEXITCODE
        } finally {
            $env:PATH = $savedPath
            $ErrorActionPreference = $saved
            Pop-Location
        }
        $flags = @($config | Where-Object { $_ -match '^\s+--' } | ForEach-Object { $_.Trim() }) -join "`n"
        if ($code -ne 0 -or !($config -match '^\s*configuration:') -or !$flags -or $flags -cne $expected) {
            throw "$name -buildconf does not match BUILD-CONFIG.txt."
        }
        if ($flags -match '--enable-(?:nonfree|gpl|version3)' -or $flags -notmatch '(?m)^--disable-network$') {
            throw "Forbidden license or network configuration in $name -buildconf"
        }
        Write-Host "Verified $name SHA-256 and LGPL build configuration."
    }
}

function Assert-ResourceMap {
    $resources = (Get-Content (Join-Path $tauriRoot 'tauri.release.conf.json') -Raw | ConvertFrom-Json).bundle.resources
    $expected = @{'release-sidecar/rclone.exe'='sidecar/rclone.exe'; 'licenses/rclone-MIT.txt'='sidecar/rclone-MIT.txt'}
    foreach ($name in Get-MediaNames) { $expected["release-sidecar/media-lgpl/$name"] = "sidecar/media-lgpl/$name" }
    if ($expected.Count -ne @($resources.PSObject.Properties).Count) { throw 'Unexpected release resource count.' }
    foreach ($key in $expected.Keys) {
        if ($resources.PSObject.Properties[$key].Value -cne $expected[$key]) { throw "Wrong NSIS destination for $key" }
    }
}
