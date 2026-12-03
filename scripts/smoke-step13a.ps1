# 职责：验证正式 Release 的 SHA-256，只在隔离 Windows Job 中启动同哈希副本。
# 输入：Windows PowerShell、Node.js 22+、FFmpeg/FFprobe 及原位 ClipEX Release。
# 输出：合成样本、离线 CDP 验收、Job 归零及临时目录清理证据。
[CmdletBinding()]
param(
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256,
    [switch]$JobChild
)

$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')

function Assert-SmokeRoot([string]$Path) {
    if ([IO.Path]::GetDirectoryName($Path) -ne $temp -or
        [IO.Path]::GetFileName($Path) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Expected an isolated STEP 13-A root directly under system TEMP.'
    }
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -LiteralPath $Path -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Smoke root is not an ordinary directory.'
        }
    }
}

if ($JobChild) {
    $root = [IO.Path]::GetFullPath($env:CLIPEX_MEDIA_SMOKE_ROOT)
    Assert-SmokeRoot $root
    $exe = Join-Path $root 'ClipEX.exe'
    $item = Get-Item -LiteralPath $exe -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        !$ExpectedSha256 -or (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'Staged EXE is missing, unsafe, or differs from the verified Release SHA-256.'
    }
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-job.cs')
    [Step12dJob]::Run($exe, $root, (Join-Path $root 'stop-job'))
    exit 0
}

$release = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe')).Path
$hash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from expected.' }

$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$ffprobe = (Get-Command ffprobe -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
Assert-SmokeRoot $root
if (Test-Path -LiteralPath $root) { throw 'Smoke root already exists.' }
$null = New-Item -Path $root -ItemType Directory

function New-Fixture([string]$Name, [string[]]$FfmpegArgs) {
    $output = Join-Path (Join-Path $root 'FixtureLibrary') $Name
    & $ffmpeg -nostdin -hide_banner -loglevel error @FfmpegArgs $output
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $output -PathType Leaf)) {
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
    Write-Output "release_sha256=$hash copy_sha256=$copyHash"

    New-Fixture 'fixture-image.png' @('-f', 'lavfi', '-i', 'color=c=steelblue:s=640x360:r=1', '-frames:v', '1', '-threads', '1', '-update', '1')
    New-Fixture 'fixture-audio.wav' @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=44100', '-t', '32', '-map_metadata', '-1', '-c:a', 'pcm_s16le')
    # Red, green and blue at the respective 15/50/85% sample times verify frequency and order.
    $videoFilter = 'color=c=red:s=640x360:r=24:d=1[r];color=c=lime:s=640x360:r=24:d=1[g];color=c=blue:s=640x360:r=24:d=1[b];[r][g][b]concat=n=3:v=1:a=0'
    New-Fixture 'fixture-video.mp4' @('-f', 'lavfi', '-i', $videoFilter, '-t', '3', '-map_metadata', '-1', '-c:v', 'libx264', '-pix_fmt', 'yuv420p')
    New-Fixture 'fixture-queue.png' @('-f', 'lavfi', '-i', 'color=c=gold:s=640x360:r=1', '-frames:v', '1', '-threads', '1', '-update', '1')

    & $node (Join-Path $PSScriptRoot 'smoke-step13a.mjs') $root $launcher $hash $ffmpeg $ffprobe
    if ($LASTEXITCODE -ne 0) { throw "STEP 13-A smoke assertions failed (exit $LASTEXITCODE)." }
} finally {
    # Only delete the checked, freshly allocated direct child; never run cleanup through a reparse point.
    Assert-SmokeRoot $root
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-SmokeRoot $root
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
