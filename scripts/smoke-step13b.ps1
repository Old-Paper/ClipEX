# 职责：验证正式 Release 哈希，在隔离 Job 中启动同哈希副本验收双库搜索。
# 输入：批准的 SHA-256、Windows PowerShell、Node.js 22+、FFmpeg/FFprobe。
# 输出：回环 CDP 断言、Job 清理及临时根删除证据。
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256
)

$ErrorActionPreference = 'Stop'

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
function Assert-SmokeRoot {
    if ([IO.Path]::GetDirectoryName($root) -ne $temp -or
        [IO.Path]::GetFileName($root) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Expected an isolated STEP 13-B root directly under system TEMP.'
    }
    if (Test-Path -LiteralPath $root) {
        $item = Get-Item -LiteralPath $root -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Smoke root is not an ordinary directory.'
        }
    }
}

$release = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe')).Path
$hash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
if ($hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from expected.' }
$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$ffprobe = (Get-Command ffprobe -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
Assert-SmokeRoot
if (Test-Path -LiteralPath $root) { throw 'Smoke root already exists.' }
$null = New-Item -Path $root -ItemType Directory

function New-Fixture([string]$RelativePath, [string[]]$Arguments) {
    $output = Join-Path $root $RelativePath
    & $ffmpeg -nostdin -hide_banner -loglevel error @Arguments $output
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $output -PathType Leaf)) {
        throw "FFmpeg synthesis failed for $RelativePath."
    }
}

try {
    foreach ($dir in 'data', 'webview', 'LibraryAlpha', 'LibraryBeta', 'local', 'roaming') {
        $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory
    }
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $release -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $hash) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_sha256=$hash copy_sha256=$copyHash"
    New-Fixture 'LibraryAlpha\alpha-source.wav' @('-f', 'lavfi', '-i', 'sine=frequency=380:sample_rate=44100', '-t', '3', '-map_metadata', '-1', '-c:a', 'pcm_s16le')
    New-Fixture 'LibraryBeta\beta-source.png' @('-f', 'lavfi', '-i', 'color=c=gold:s=640x360:r=1', '-frames:v', '1', '-threads', '1', '-update', '1')
    & $node (Join-Path $PSScriptRoot 'smoke-step13b.mjs') $root $launcher $hash $ffmpeg $ffprobe
    if ($LASTEXITCODE -ne 0) { throw "STEP 13-B smoke assertions failed (exit $LASTEXITCODE)." }
} finally {
    Assert-SmokeRoot
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-SmokeRoot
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
