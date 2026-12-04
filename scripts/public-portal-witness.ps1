# 职责：在新建的空 TEMP 根与 Job 中启动同哈希 Release 的真实网络见证。
# 输入：候选 EXE、明确的 SHA256；Host 导航由单独 UIA 观察器执行。
# 输出：根/程序身份、退出结果；不会读取或修改已安装的 ClipEX。
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Release,
      [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256)
$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$root = [IO.Path]::GetFullPath((Join-Path $temp ('clipex-step11a-' + [guid]::NewGuid())))
if ([IO.Path]::GetDirectoryName($root) -ne $temp -or (Test-Path -LiteralPath $root)) { throw 'Invalid fresh root.' }
$item = Get-Item -LiteralPath $Release
if (!$item.PSIsContainer -and !($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
    (Get-FileHash -LiteralPath $item.FullName).Hash -eq $ExpectedSha256) {
    $null = New-Item -ItemType Directory -Path $root
} else { throw 'Candidate mismatch.' }
$job = $null
try {
foreach ($dir in 'data','webview','FixtureLibrary/Saved','local','roaming','stage-temp') {
    $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory -Force
}
$exe = Join-Path $root 'ClipEX.exe'
Copy-Item -LiteralPath $item.FullName -Destination $exe
if ((Get-FileHash -LiteralPath $exe).Hash -ne $ExpectedSha256) { throw 'Copy mismatch.' }
[IO.File]::WriteAllText((Join-Path $root 'public-witness.marker'), 'clipex-public-portal-witness-v1')
$job = Start-Job -ArgumentList $exe,$root,$PSScriptRoot -ScriptBlock {
    param($e,$r,$s)
    $ErrorActionPreference = 'Stop'
    Add-Type -Path (Join-Path $s 'smoke-step12d-job.cs')
# No Chromium overrides, CDP, test URL, inherited proxies, cookies or application configuration.
foreach ($var in Get-ChildItem Env:) {
    if ($var.Name -match '^(CLIPEX_|WEBVIEW2_|(?:HTTP|HTTPS|ALL|NO)_PROXY$)') {
        [Environment]::SetEnvironmentVariable($var.Name, $null, 'Process')
    }
}
    $env:APPDATA = Join-Path $r 'roaming'
    $env:LOCALAPPDATA = Join-Path $r 'local'
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $r 'webview'
    $env:CLIPEX_MEDIA_SMOKE_ROOT = $r
    $prior = [Console]::Out
    $log = New-Object IO.StringWriter
    try {
        [Console]::SetOut($log)
        [Step12dJob]::RunPublicWitness($e, $r, (Join-Path $r 'stop-job'))
    } finally { [Console]::SetOut($prior); Write-Output $log.ToString(); $log.Dispose() }
}
Write-Output "public_witness_root=$root"
Write-Output "same_release_sha256=$ExpectedSha256"
& (Join-Path $PSScriptRoot 'public-portal-uia.ps1') -Exe $exe
} finally {
    if ($job) {
        [IO.File]::WriteAllText((Join-Path $root 'stop-job'), 'stop')
        $done = Wait-Job $job -Timeout 36
        if (!$done) { Stop-Job $job }
        Receive-Job $job -ErrorAction Continue
        Write-Output "supervisor_state=$($job.State)"
        Remove-Job $job
    }
    Write-Output "release_unchanged=$((Get-FileHash -LiteralPath $item.FullName).Hash -eq $ExpectedSha256)"
    Write-Output "root_consumed=$(Test-Path (Join-Path $root 'public-witness.used')) db_initialized=$(Test-Path (Join-Path $root 'data/library.db')) main_profile=$(Test-Path (Join-Path $root 'webview/EBWebView'))"
    Write-Output "new_library_files=$(@(Get-ChildItem -LiteralPath (Join-Path $root 'FixtureLibrary/Saved') -File -ErrorAction SilentlyContinue).Count)"
    if (Test-Path -LiteralPath (Join-Path $root 'data/library.db')) {
        python -c "import sqlite3,sys,pathlib; p=pathlib.Path(sys.argv[1]).resolve(); db=sqlite3.connect(p.as_uri()+'?mode=ro',uri=True); print('indexed_assets=%s rights_rows=%s'%(db.execute('select count(*) from assets').fetchone()[0],db.execute('select count(*) from asset_rights').fetchone()[0])); db.close()" (Join-Path $root 'data/library.db')
    }
    $actual = (Resolve-Path -LiteralPath $root).ProviderPath
    if ($actual -ne $root -or [IO.Path]::GetDirectoryName($actual) -ne $temp -or
        [IO.Path]::GetFileName($actual) -notmatch '^clipex-step11a-[0-9a-f-]{36}$' -or
        ((Get-Item -LiteralPath $actual).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unsafe cleanup path.' }
    Remove-Item -LiteralPath $actual -Recurse -Force
    Write-Output "temporary_root_removed=$(!(Test-Path -LiteralPath $actual))"
}
