# 职责：核验 Stage B Release 与 Rclone，并用 Windows Job 启动完全隔离的工作副本。
# 输入：带 sync-smoke 特性的 Release、其批准的 SHA-256、Node.js 和本机 Rclone。
# 输出：可复核的 Release/Rclone 版本，UI/磁盘/SQLite 证据和临时根清理结果。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256,
    [string]$Release = '',
    [string]$Rclone = '',
    [string]$EvidencePng = '',
    [switch]$JobChild
)

$ErrorActionPreference = 'Stop'
if (!$Release) { $Release = Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe' }
if (!$Rclone) { $Rclone = Join-Path $PSScriptRoot '../src-tauri/target/release/sidecar/rclone.exe' }
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')

function Assert-Root([string]$Path) {
    if (![IO.Path]::IsPathRooted($Path) -or [IO.Path]::GetFullPath($Path) -cne $Path -or
        [IO.Path]::GetDirectoryName($Path) -ne $temp -or
        [IO.Path]::GetFileName($Path) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Not an absolute fixture root directly under TEMP.'
    }
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -LiteralPath $Path -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Fixture root must be an ordinary directory.'
        }
    }
}

function Assert-Tree([string]$Path) {
    foreach ($item in Get-ChildItem -LiteralPath $Path -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Refusing recursive cleanup through a fixture reparse point.'
        }
        if ($item.PSIsContainer) { Assert-Tree $item.FullName }
    }
}

function Get-CheckedFile([string]$Path, [string]$Sha256) {
    $item = Get-Item -LiteralPath (Resolve-Path -LiteralPath $Path).Path -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Expected an ordinary executable.'
    }
    $hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash
    if ($Sha256 -and $hash -ne $Sha256) { throw 'Release SHA-256 did not match.' }
    return @{ Path = $item.FullName; Hash = $hash; Length = $item.Length }
}

$exe = Get-CheckedFile $Release $ExpectedSha256
if ($JobChild) {
    $root = $env:CLIPEX_MEDIA_SMOKE_ROOT
    Assert-Root $root
    if ($env:CLIPEX_STAGE_B_SMOKE -ne '1') { throw 'Stage B flag missing in Job child.' }
    if ($env:WEBVIEW2_USER_DATA_FOLDER -cne [IO.Path]::Combine($root, 'webview')) {
        throw 'Stage B requires the dedicated WebView2 profile in its Job child.'
    }
    $childEntries = @(Get-ChildItem -LiteralPath $root -Force)
    if ($childEntries.Length) {
        throw "Stage B Job child requires a fresh empty fixture root (found $($childEntries.Name -join ', '))."
    }
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-job.cs')
    # Override profile paths only after PowerShell starts; its startup creates USERPROFILE.
    $env:APPDATA = Join-Path $root 'roaming'
    $env:LOCALAPPDATA = Join-Path $root 'local'
    $env:USERPROFILE = Join-Path $root 'profile'
    $env:HOME = $env:USERPROFILE
    [Step12dJob]::Run($exe.Path, $root, (Join-Path $root 'stop-job'))
    exit 0
}

$sidecar = Get-CheckedFile $Rclone ''
if ([IO.Path]::GetFileName($sidecar.Path) -ne 'rclone.exe') { throw 'Rclone executable must be named rclone.exe.' }
# The Release fixture uses only the adjacent install sidecar, never ambient PATH.
$adjacent = Join-Path ([IO.Path]::GetDirectoryName($exe.Path)) 'sidecar/rclone.exe'
if ((Get-CheckedFile $adjacent $sidecar.Hash).Path -ne $sidecar.Path) {
    throw 'Stage B requires the adjacent sidecar/rclone.exe.'
}
if ($EvidencePng) {
    if (![IO.Path]::IsPathFullyQualified($EvidencePng) -or [IO.Path]::GetFullPath($EvidencePng) -cne $EvidencePng -or
        [IO.Path]::GetDirectoryName($EvidencePng) -ne $temp -or
        [IO.Path]::GetFileName($EvidencePng) -notmatch '\Aclipex-stage-b-[a-z0-9-]+\.png\z' -or
        (Test-Path -LiteralPath $EvidencePng)) {
        throw 'Evidence PNG must be a new absolute clipex-stage-b-*.png directly under TEMP.'
    }
}
$node = (Get-Command node -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
Assert-Root $root
if (Test-Path -LiteralPath $root) { throw 'Fixture root already exists.' }
$null = New-Item -Path $root -ItemType Directory
try {
    $version = & $sidecar.Path --config NUL version
    if ($LASTEXITCODE -ne 0 -or $version[0] -notmatch '^rclone v[0-9]+\.[0-9]+\.[0-9]+') { throw 'Unexpected Rclone version output.' }
    Write-Output "release_bytes=$($exe.Length) release_sha256=$($exe.Hash)"
    Write-Output "rclone_sha256=$($sidecar.Hash) rclone_version=$($version[0])"
    $nodeArgs = @((Join-Path $PSScriptRoot 'stage-b-runner.mjs'), $root, $launcher, $exe.Path, $exe.Hash, $sidecar.Path)
    if ($EvidencePng) { $nodeArgs += $EvidencePng }
    & $node @nodeArgs
    if ($LASTEXITCODE -ne 0) { throw "Stage B Release smoke failed (exit $LASTEXITCODE)." }
} finally {
    Assert-Root $root
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-Root $root
        Assert-Tree $root
        try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }
        catch {
            if ($attempt -eq 19) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
    if (Test-Path -LiteralPath $root) { throw 'Fixture temporary root remains.' }
    Write-Output 'temp_root_removed=true'
    $null = Get-CheckedFile $exe.Path $exe.Hash
    $null = Get-CheckedFile $sidecar.Path $sidecar.Hash
    Write-Output 'release_sha256_unchanged=true rclone_sha256_unchanged=true'
}
