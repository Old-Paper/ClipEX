# 职责：显式启用隔离桌面冒烟，或为其子进程执行受限的 Win32 采样。
# 输入：正式 Release 预期 SHA-256，或隔离启动器传入的有限采样请求。
# 输出：窗口命中、合成桌面 RGB 及真正鼠标交互证据；不操作用户实例。
[CmdletBinding(DefaultParameterSetName = 'Smoke')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Smoke')]
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256,
    [Parameter(Mandatory, ParameterSetName = 'Probe')]
    [ValidatePattern('^[A-Za-z0-9+/=]+$')]
    [string]$Probe
)

$ErrorActionPreference = 'Stop'
if ($PSCmdlet.ParameterSetName -eq 'Smoke') {
    & (Join-Path $PSScriptRoot 'smoke-step12d-hotfix.ps1') -ExpectedSha256 $ExpectedSha256 -Visual
    return
}

# No child operation is permitted against the original EXE or another installed copy.
if (!$env:CLIPEX_MEDIA_SMOKE_ROOT) { throw 'Desktop probe requires an isolated smoke root.' }
$root = [IO.Path]::GetFullPath($env:CLIPEX_MEDIA_SMOKE_ROOT)
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
if ([IO.Path]::GetDirectoryName($root) -ne $temp -or
    [IO.Path]::GetFileName($root) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z' -or
    (Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Desktop probe refuses a non-isolated root.'
}
if ($Probe.Length -gt 4096) { throw 'Desktop probe payload is too large.' }
$request = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Probe)) | ConvertFrom-Json
$app = Get-Process -Id ([int]$request.app)
if ($app.Path -ne (Join-Path $root 'ClipEX.exe')) { throw 'Desktop probe PID is not the staged EXE.' }
$file = Get-Item -LiteralPath $app.Path -Force
if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Desktop probe refuses an indirect executable.' }

Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-visual.cs')
$names = [string[]]@($request.points | ForEach-Object { $_.name })
$xs = [int[]]@($request.points | ForEach-Object { $_.x })
$ys = [int[]]@($request.points | ForEach-Object { $_.y })
[Step12dVisual]::Run($app.Id, [long]$request.hwnd, [int]$request.host, [int]$request.portal, [string]$request.action, $names, $xs, $ys) |
    ConvertTo-Json -Depth 5 -Compress
