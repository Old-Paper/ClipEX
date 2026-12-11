# 职责：用已核验的 Windows Release 副本启动版权标识桌面验收并清理夹具。
# 输入：Release 路径、固定 SHA-256、本机 Node.js 24+ 和 FFmpeg/FFprobe，可选截图路径。
# 输出：原件哈希、真实 UI/SQLite/进程证据、可选 TEMP 截图和临时根清理结果。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Release,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256,
    [string]$EvidencePng = ''
)

$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')

function Assert-Root([string]$Path) {
    if ([IO.Path]::GetFullPath($Path) -cne $Path -or [IO.Path]::GetDirectoryName($Path) -ne $temp -or
        [IO.Path]::GetFileName($Path) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Expected an absolute, normalized fixture root directly under TEMP.'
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

$source = Get-Item -LiteralPath (Resolve-Path -LiteralPath $Release).Path -Force
if ($source.PSIsContainer -or ($source.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    $source.Name -ne 'ClipEX.exe' -or (Get-FileHash -LiteralPath $source.FullName -Algorithm SHA256).Hash -ne $ExpectedSha256) {
    throw 'Release must be an ordinary ClipEX.exe with the expected SHA-256.'
}
if ($EvidencePng -and (![IO.Path]::IsPathRooted($EvidencePng) -or [IO.Path]::GetFullPath($EvidencePng) -cne $EvidencePng -or
    [IO.Path]::GetDirectoryName($EvidencePng) -ne $temp -or
    [IO.Path]::GetFileName($EvidencePng) -cnotmatch '\Aclipex-copyright-[a-z0-9-]+\.png\z' -or
    (Test-Path -LiteralPath $EvidencePng))) {
    throw 'Screenshot must be a new absolute clipex-copyright-*.png directly under TEMP.'
}

$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$ffprobe = (Get-Command ffprobe -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
Assert-Root $root
if (Test-Path -LiteralPath $root) { throw 'Fixture root already exists.' }
$null = New-Item -Path $root -ItemType Directory
try {
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $source.FullName -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $ExpectedSha256) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_bytes=$($source.Length) release_sha256=$copyHash copy_sha256=$copyHash"
    $argsList = @((Join-Path $PSScriptRoot 'copyright-badge-live.mjs'), $root, $launcher, $copyHash, $ffmpeg, $ffprobe)
    if ($EvidencePng) { $argsList += $EvidencePng }
    & $node @argsList
    if ($LASTEXITCODE -ne 0) { throw "Copyright badge desktop assertions failed (exit $LASTEXITCODE)." }
} finally {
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
    if ((Get-FileHash -LiteralPath $source.FullName -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'Release hash changed during the test.'
    }
    Write-Output 'temp_root_removed=true release_sha256_unchanged=true'
}