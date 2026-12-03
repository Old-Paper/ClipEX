# 职责：验证并复制正式 Release EXE 到一次性目录，启动全离线 CDP 冒烟并清理。
# 输入：Windows PowerShell、Node.js 22+、FFmpeg 及已构建的正式 ClipEX Release。
# 输出：正式/副本 SHA-256、离线验证结果、Job 剩余进程及临时目录清理证据。
[CmdletBinding()]
param(
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256,
    [switch]$JobChild
)

$ErrorActionPreference = 'Stop'

if ($JobChild) {
    # The Node orchestrator only supplies its exact staged path; never launch the official EXE.
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $root = [IO.Path]::GetFullPath($env:CLIPEX_MEDIA_SMOKE_ROOT)
    if ([IO.Path]::GetDirectoryName($root) -ne $temp -or
        [IO.Path]::GetFileName($root) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'The Job launcher requires a STEP 12-D temporary root.'
    }
    $exe = Join-Path $root 'ClipEX.exe'
    if (!$ExpectedSha256 -or (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'Staged EXE SHA-256 differs from the verified Release.'
    }
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-job.cs')
    [Step12dJob]::Run($exe, $root, (Join-Path $root 'stop-job'))
    exit 0
}

$release = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe')).Path
$hash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from the expected value.' }

$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
if ([IO.Path]::GetDirectoryName($root) -ne $temp -or (Test-Path -LiteralPath $root)) {
    throw 'Could not allocate a unique temporary smoke directory.'
}
$null = New-Item -Path $root -ItemType Directory
try {
    foreach ($dir in 'data', 'webview', 'PaperLib', 'Downloads', 'local', 'roaming') {
        $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory
    }
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $release -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $hash) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_sha256=$hash copy_sha256=$copyHash"
    & $ffmpeg -nostdin -hide_banner -loglevel error -f lavfi -i 'sine=frequency=440:sample_rate=44100' `
        -t 1 -map_metadata -1 -c:a libmp3lame (Join-Path $root 'fixture.mp3')
    if ($LASTEXITCODE -ne 0) { throw 'FFmpeg fixture synthesis failed.' }
    & $ffmpeg -nostdin -hide_banner -loglevel error -f lavfi -i 'sine=frequency=660:sample_rate=44100' `
        -t 1 -map_metadata -1 -c:a libmp3lame (Join-Path $root 'silent.mp3')
    if ($LASTEXITCODE -ne 0) { throw 'FFmpeg silent fixture synthesis failed.' }
    & $node (Join-Path $PSScriptRoot 'smoke-step12d.mjs') $root $launcher $hash
    if ($LASTEXITCODE -ne 0) { throw "STEP 12-D smoke assertions failed (exit $LASTEXITCODE)." }
    if ((Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash -ne $hash) {
        throw 'The official Release changed while its copy was under test.'
    }
} finally {
    # Delete only the verified direct child we created; do not recurse through a replaced root.
    if ([IO.Path]::GetDirectoryName($root) -ne $temp -or
        [IO.Path]::GetFileName($root) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Refusing cleanup outside the verified temporary smoke root.'
    }
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        $item = Get-Item -LiteralPath $root -Force
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Smoke root became a reparse point.' }
        try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }
        catch {
            if ($attempt -eq 19) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
    if (Test-Path -LiteralPath $root) { throw 'Smoke temporary root remains.' }
    Write-Output 'temp_root_removed=true'
}
