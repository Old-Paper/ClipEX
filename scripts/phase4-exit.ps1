# 职责：校验隔离进程、主窗销毁及其 WebView 退出，再点选该进程实际托盘命令。
# 输入：同哈希副本 PID、握手根、两枚已鉴权的 WebView PID。
# 输出：托盘驻留、主窗关闭、受控完全退出的可复查结果。
param([Parameter(Mandatory)][int]$App,[Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][int]$MainBrowser,[Parameter(Mandatory)][int]$PortalBrowser,
    [Parameter(Mandatory)][string]$ExpectedSha256)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $Root 'ClipEX.exe'
$proc = Get-Process -Id $App
if ($proc.Path -ne $exe -or [IO.File]::ReadAllText((Join-Path $Root 'phase4-fixture.ready')) -cne [string]$App -or
    (Get-FileHash -LiteralPath $exe).Hash -ne $ExpectedSha256) { throw 'Tray fixture identity mismatch' }
Add-Type -Path (Join-Path $PSScriptRoot 'phase4-tray.cs')
$originalWindow = $proc.MainWindowHandle
if ($originalWindow -eq [IntPtr]::Zero -or !$proc.CloseMainWindow()) { throw 'Fixture main-window close failed' }
$watch = [Diagnostics.Stopwatch]::StartNew()
do {
    $proc.Refresh()
    if ($proc.HasExited) { throw 'Close did not keep isolated tray alive' }
    $views = @(Get-Process -Id $MainBrowser,$PortalBrowser -ErrorAction SilentlyContinue)
    if (!$views.Count -and ![Phase4Tray]::IsWindow($originalWindow)) { break }
    Start-Sleep -Milliseconds 150
} while ($watch.Elapsed.TotalSeconds -lt 28)
$retired = !$views.Count -and ![Phase4Tray]::IsWindow($originalWindow)
$hint = 'main_window={0} main_browser={1} portal_browser={2}' -f ([Phase4Tray]::IsWindow($originalWindow)),($views.Id -contains $MainBrowser),($views.Id -contains $PortalBrowser)
[Phase4Tray]::Quit($App)
if (!$proc.WaitForExit(12000)) { throw ('Fixture did not exit via tray command: ' + $hint) } # Job controller checks exit code
if (!$retired) { throw ('Fixture webview retirement failed; real tray quit successful: ' + $hint) }
Write-Output 'tray_resident_without_webviews=true tray_quit=true'
