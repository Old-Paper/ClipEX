# 职责：校验原位 Release，只在隔离 Windows Job 中启动同哈希副本。
# 输入：批准的 SHA-256、Windows PowerShell、Node.js 22+、FFmpeg 和 FFprobe。
# 输出：合成 MP3、隔离 MCP/CDP 验收、进程归零和临时根清理证据。
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256,
    [switch]$Rights,
    [switch]$Organize,
    [switch]$Onboarding,
    [switch]$Update,
    [ValidateSet('Preflight', 'Witness', 'Lifecycle', 'Deterministic')][string]$Phase4,
    [switch]$JobChild
)

$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')

function Assert-SmokeRoot([string]$Path) {
    if ([IO.Path]::GetDirectoryName($Path) -ne $temp -or
        [IO.Path]::GetFileName($Path) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Expected an isolated STEP 13-C root directly under system TEMP.'
    }
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -LiteralPath $Path -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Smoke root is not an ordinary directory.'
        }
    }
}

function Assert-OrdinaryTree([string]$Path) {
    foreach ($item in Get-ChildItem -LiteralPath $Path -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Refusing recursive cleanup through a reparse point in the isolated root.'
        }
        if ($item.PSIsContainer) { Assert-OrdinaryTree $item.FullName }
    }
}

if ($JobChild) {
    $root = [IO.Path]::GetFullPath($env:CLIPEX_MEDIA_SMOKE_ROOT)
    Assert-SmokeRoot $root
    if (($env:CLIPEX_MCP_SMOKE -ne '1' -and $env:CLIPEX_PORTAL_PHASE4 -ne '1') -or
        $env:WEBVIEW2_USER_DATA_FOLDER -ne (Join-Path $root 'webview')) {
        throw 'MCP smoke job is missing its dedicated isolation settings.'
    }
    $exe = Join-Path $root 'ClipEX.exe'
    $item = Get-Item -LiteralPath $exe -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'The isolated EXE differs from the verified Release SHA-256 or is unsafe.'
    }
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-job.cs')
    [Step12dJob]::Run($exe, $root, (Join-Path $root 'stop-job'))
    exit 0
}

if (!$env:CARGO_TARGET_DIR) { throw 'CARGO_TARGET_DIR must identify the verified build output.' }
$release = (Resolve-Path -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'release/ClipEX.exe')).Path
$releaseItem = Get-Item -LiteralPath $release -Force
if ($releaseItem.PSIsContainer -or ($releaseItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The original Release must be an ordinary file.'
}
$hash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
if ($hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from expected.' }
$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$ffprobe = (Get-Command ffprobe -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
Assert-SmokeRoot $root
if (Test-Path -LiteralPath $root) { throw 'Smoke root already exists.' }
$null = New-Item -Path $root -ItemType Directory

function New-Audio([string]$Dir, [string]$Name, [int]$Frequency) {
    $path = Join-Path $Dir $Name
    & $ffmpeg -nostdin -hide_banner -loglevel error -f lavfi -i "sine=frequency=${Frequency}:sample_rate=44100" `
        -t 1 -map_metadata -1 -c:a libmp3lame $path
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "FFmpeg synthesis failed for $Name."
    }
}

try {
    foreach ($dir in 'data', 'webview', 'FixtureLibrary', 'local', 'roaming') {
        $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory
    }
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $release -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $hash) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_path=$release release_bytes=$($releaseItem.Length) release_sha256=$hash"
    Write-Output "copy_path=$staged copy_sha256=$copyHash"

    # Unicode code points keep the launcher compatible with Windows PowerShell 5.1.
    $inbox = Join-Path (Join-Path $root 'FixtureLibrary') (-join [char[]](0x672A, 0x5206, 0x7C7B))
    $null = New-Item -Path $inbox -ItemType Directory
    if ($Phase4) {
        $null = New-Item -Path (Join-Path $root 'FixtureLibrary/Saved') -ItemType Directory
        New-Audio $root 'phase4-chime.mp3' 440
        & $ffmpeg -nostdin -hide_banner -loglevel error -f lavfi -i 'testsrc2=size=320x240:rate=1' `
            -frames:v 1 -c:v mjpeg -update 1 (Join-Path $root 'phase4-pin.jpg')
        if ($LASTEXITCODE -ne 0) { throw 'Failed to generate Phase 4 JPEG.' }
        $marker = if ($Phase4 -eq 'Deterministic') { 'clipex-phase4-deterministic-v1' } else { 'clipex-phase4-offline-v1' }
        [IO.File]::WriteAllText((Join-Path $root 'phase4-fixture.marker'), $marker)
    } else {
        New-Audio $inbox 'scary-tone.mp3' 330
        New-Audio $inbox 'creepy-tone.mp3' 660
    }
    # Keep the Node/CDP client on loopback regardless of the invoking shell's proxy.
    $proxyEnv = @{}
    try {
        foreach ($name in 'HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY', 'NO_PROXY') {
            $proxyEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
            $value = if ($name -eq 'NO_PROXY') { '127.0.0.1' } else { 'http://127.0.0.1:1' }
            [Environment]::SetEnvironmentVariable($name, $value, 'Process')
        }
        $scenario = if ($Update) { 'update' } elseif ($Onboarding) { 'onboarding' } elseif ($Rights) { 'rights' } elseif ($Organize) { 'organize' } else { 'matrix' }
        if ($Phase4) {
            & $node (Join-Path $PSScriptRoot 'phase4-runner.mjs') $root $launcher $hash $ffmpeg $ffprobe $Phase4
        } else {
            & $node (Join-Path $PSScriptRoot 'smoke-step13c.mjs') $root $launcher $hash $ffmpeg $ffprobe $scenario
        }
        if ($LASTEXITCODE -ne 0) { throw "STEP 13-C $scenario smoke assertions failed (exit $LASTEXITCODE)." }
    } finally {
        foreach ($name in $proxyEnv.Keys) { [Environment]::SetEnvironmentVariable($name, $proxyEnv[$name], 'Process') }
    }
} finally {
    Assert-SmokeRoot $root
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-SmokeRoot $root
        Assert-OrdinaryTree $root
        try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }
        catch {
            if ($attempt -eq 19) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
    if (Test-Path -LiteralPath $root) { throw 'Smoke temporary root remains.' }
    Write-Output 'temp_root_removed=true'
    if ((Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash -ne $hash) {
        throw 'The official Release changed while its copy was under test.'
    }
    Write-Output 'release_sha256_unchanged=true'
}
