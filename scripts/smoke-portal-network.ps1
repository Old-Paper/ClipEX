# 职责：在新临时资料与真实 Windows 桌面上验收 Release 手动代理、显式直连、返回和退出。
# 输入：已批准的 Release SHA-256（或仅验证驱动与代理自检的 -FixtureOnly），已解锁的交互式桌面。
# 输出：公网正文、原生几何/像素、真实拖边与面板显隐、PID/路由及目录清理证据。
[CmdletBinding(DefaultParameterSetName='Release')]
param(
    [Parameter(Mandatory, ParameterSetName='Release')]
    [ValidatePattern('^[0-9A-Fa-f]{64}$')][string]$ReleaseSha256,
    [Parameter(ParameterSetName='Release')][string]$ReleasePath,
    [Parameter(ParameterSetName='Release')][switch]$FirstFrameOnly,
    [Parameter(Mandatory, ParameterSetName='Fixture')][switch]$FixtureOnly
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$name = 'clipex-step11a-' + [Guid]::NewGuid().ToString('N')
$root = Join-Path $temp $name
$exe = Join-Path $root 'ClipEX.exe'
$config = Join-Path $root 'data\config.json'
$portalProfile = Join-Path $root 'data\portal_webview'
$proxyScript = Join-Path $PSScriptRoot 'smoke-portal-network-proxy.mjs'
$proxyLog = Join-Path $root 'proxy-events.jsonl'
$node = (Get-Command node.exe -CommandType Application).Source
$testUrl = 'https://www.baidu.com/robots.txt'
$marker = 'User-agent: Baiduspider'
$identity = @{}
$baseline = @{}
$created = $false
$lastUiPid = 0
$proxy = $null
$first = $null

function Assert-That($condition, [string]$message) {
    if (!$condition) { throw $message }
}
function Await([string]$description, [int]$seconds, [scriptblock]$probe) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        $result = & $probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 250
    } while ($watch.Elapsed.TotalSeconds -lt $seconds)
    throw "Timed out (${seconds}s): $description"
}
function Get-ProcessLinks {
    @(Get-CimInstance Win32_Process -Property Name,ProcessId,ParentProcessId,CreationDate)
}
function Get-OwnedProcesses {
    $snapshot = @(Get-ProcessLinks)
    $byPid = @{}
    foreach ($p in $snapshot) { $byPid[[int]$p.ProcessId] = $p }
    $browserAndApp = @(Get-CimInstance Win32_Process -Filter "Name='ClipEX.exe' OR Name='msedgewebview2.exe'" -Property Name,ProcessId,ParentProcessId,CreationDate,ExecutablePath,CommandLine)
    foreach ($p in $browserAndApp) {
        if ($p.CreationDate -ne $byPid[[int]$p.ProcessId].CreationDate) { continue }
        $byPid[[int]$p.ProcessId] = $p
        if ($p.ExecutablePath -ieq $exe -or ($p.Name -ieq 'msedgewebview2.exe' -and $p.CommandLine -and
                $p.CommandLine.IndexOf($root + '\', [StringComparison]::OrdinalIgnoreCase) -ge 0 -and
                $p.CommandLine -match '--user-data-dir=')) {
            $identity[[int]$p.ProcessId] = $p.CreationDate
        }
    }
    do {
        $prior = $identity.Count
        foreach ($p in $snapshot) {
            if (!$identity.ContainsKey([int]$p.ParentProcessId) -or $identity.ContainsKey([int]$p.ProcessId) -or
                $baseline.ContainsKey([int]$p.ProcessId) -or $p.CreationDate -lt $identity[[int]$p.ParentProcessId]) { continue }
            $parent = $byPid[[int]$p.ParentProcessId]
            if ($parent -and $parent.CreationDate -ne $identity[[int]$p.ParentProcessId]) { continue }
            $identity[[int]$p.ProcessId] = $p.CreationDate
        }
    } while ($identity.Count -ne $prior)
    $byPid.Values | Where-Object {
        !$baseline.ContainsKey([int]$_.ProcessId) -and $identity.ContainsKey([int]$_.ProcessId) -and
        $identity[[int]$_.ProcessId] -eq $_.CreationDate
    }
}
function Get-Events {
    if (Test-Path -LiteralPath $proxyLog) {
        @(Get-Content -LiteralPath $proxyLog -Encoding UTF8) | Where-Object Length -GT 0 | ForEach-Object { $_ | ConvertFrom-Json }
    }
}
function New-Start([string]$program, [string]$arguments) {
    $info = New-Object Diagnostics.ProcessStartInfo($program, $arguments)
    $info.WorkingDirectory = $root
    $info.UseShellExecute = $false
    return $info
}
function Confirm-Config([string]$mode, [string]$endpoint) {
    $actual = (Get-Content -LiteralPath $config -Encoding UTF8 -Raw | ConvertFrom-Json).network_proxy
    Assert-That ($actual.mode -ceq $mode -and [string]$actual.manual_url -ceq $endpoint) "Unexpected isolated network_proxy config: $($actual | ConvertTo-Json -Compress)"
    Write-Host "persisted network_proxy=$($actual | ConvertTo-Json -Compress)"
}
function Confirm-AppArgs($process) {
    Assert-That ($process.ExecutablePath -ieq $exe -and $process.CommandLine -match '(?i)^(?:"[^\"]+"|\S+) --isolated-media-smoke --portal-network-smoke$') 'ClipEX executable or restart isolation arguments differ'
    Write-Host "app PID=$($process.ProcessId), argv=--isolated-media-smoke --portal-network-smoke"
}
function Confirm-Route([string]$kind, [int]$port) {
    $browser = Await "isolated Portal WebView2 browser process ($kind)" 18 {
        Get-OwnedProcesses | Where-Object {
            $_.Name -ieq 'msedgewebview2.exe' -and $_.CommandLine -and
            $_.CommandLine.IndexOf($portalProfile, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and
            $_.CommandLine -notmatch '(?:^|\s)--type='
        } | Select-Object -First 1
    }
    $script:portalBrowserPid = [int]$browser.ProcessId
    $cmdLine = $browser.CommandLine
    $tokens = [PortalNetworkUi]::ParseCommandLine($cmdLine)
    $servers = @($tokens | Where-Object { $_.StartsWith('--proxy-server=', [StringComparison]::OrdinalIgnoreCase) })
    Assert-That ($servers.Count -eq 1) 'Expected exactly one explicit proxy-server switch'
    $server = $servers[0].Substring('--proxy-server='.Length)
    Assert-That (([regex]::Matches($cmdLine, '(?:^|[ "\s])--proxy-server=')).Count -eq 1 -and
        $cmdLine.Contains('--proxy-bypass-list=<-loopback>') -and $cmdLine.Contains('--disable-quic') -and
        $cmdLine.Contains('--force-webrtc-ip-handling-policy=disable_non_proxied_udp') -and
        $cmdLine -notmatch '--remote-debugging-(?:port|pipe)|--no-proxy-server|--proxy-pac-url') 'Unexpected or unsafe Portal browser switches'
    if ($kind -eq 'manual') {
        Assert-That ($server -ceq "http=http://clipex-denied.invalid:1;https=http://127.0.0.1:$port;socks=http://clipex-denied.invalid:1") "Manual browser route mismatch: $server"
    } else {
        Assert-That ($server -match '^http://127\.0\.0\.1:(\d+)$') "Direct browser route mismatch: $server"
        $gateway = [int]$Matches[1]
        $resolver = @($tokens | Where-Object { $_.StartsWith('--host-resolver-rules=', [StringComparison]::OrdinalIgnoreCase) })
        Assert-That ($gateway -ge 1024 -and $gateway -ne $port -and $resolver.Count -eq 1 -and
            $resolver[0] -ceq '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1') 'Direct browser gateway or exact resolver rule mismatch'
        Write-Host $resolver[0]
        $listener = Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort $gateway
        Assert-That ($listener.OwningProcess -eq $lastUiPid) 'Direct browser gateway is not owned by the restarted ClipEX process'
    }
    Write-Host "$kind Portal browser PID=$($browser.ProcessId); --proxy-server=$server; loopback bypass removed; QUIC/WebRTC UDP blocked"
}
function Wait-Ui([int]$appPid, [string]$role, [string]$name) {
    $null = Await "UI $role '$name' in PID $appPid" 22 { [PortalNetworkUi]::Visible($appPid, $role, $name) }
}
function Click-Ui([int]$appPid, [string]$role, [string]$name, [switch]$HostOnly) {
    Wait-Ui $appPid $role $name
    Write-Host ([PortalNetworkUi]::Click($appPid, $role, $name, $HostOnly.IsPresent))
}
function Open-TestPage([int]$appPid, [string]$route) {
    $url = "${testUrl}?clipex-smoke=$name-$route"
    Click-Ui $appPid 'button' '素材浏览器'
    Click-Ui $appPid 'edit' '新标签页网址'
    [PortalNetworkUi]::NavigateFromEdit($appPid, '新标签页网址', $url)
    Write-Host "navigated $url"
    return $url
}
function Describe-Tree([object[]]$tree) {
    ($tree | Sort-Object ProcessId | ForEach-Object { "$($_.Name):$($_.ProcessId)" }) -join ', '
}
function Confirm-Clean([string]$phase) {
    $null = Await "$phase process tree is empty" 18 { @(Get-OwnedProcesses).Count -eq 0 }
    Write-Host "$phase process-tree residual=0"
}

try {
    $null = New-Item -ItemType Directory -Path $root
    $created = $true
    $null = New-Item -ItemType Directory -Path (@('data', 'webview', 'roaming', 'local') | ForEach-Object { Join-Path $root $_ })
    $drivers = @('smoke-portal-network-ui.cs', 'smoke-portal-window.cs') | ForEach-Object { Join-Path $PSScriptRoot $_ }
    Add-Type -Path $drivers -ReferencedAssemblies UIAutomationClient,UIAutomationTypes,WindowsBase,System.Core
    $startProxy = New-Start $node ('"' + $proxyScript + '" "' + $root + '"')
    $startProxy.CreateNoWindow = $true
    $proxy = [Diagnostics.Process]::Start($startProxy)
    $portFile = Join-Path $root 'proxy-port'
    $port = [int](Await 'loopback proxy READY' 12 {
        if ($proxy.HasExited) { throw "Proxy exited: $($proxy.ExitCode)" }
        if (Test-Path -LiteralPath $portFile) { Get-Content -LiteralPath $portFile -Encoding UTF8 }
    })
    Assert-That ($port -ge 1024) 'Invalid local proxy port'
    $endpoint = "http://127.0.0.1:$port"
    if ($FixtureOnly) {
        $output = (& curl.exe --noproxy 'empty.invalid' --proxy $endpoint --silent --show-error --fail --max-time 15 $testUrl) -join "`n"
        Assert-That ($LASTEXITCODE -eq 0 -and $output.Contains($marker)) 'CONNECT fixture failed to return trusted public TLS body'
        & curl.exe --noproxy 'empty.invalid' --proxy $endpoint --silent --fail --max-time 6 'https://example.com/' | Out-Null
        Assert-That ($LASTEXITCODE -ne 0 -and @(Get-Events | Where-Object { $_.kind -eq 'denied' -and $_.control }).Count -ge 1) 'CONNECT fixture did not reject another destination'
        Write-Host ((Get-Events | ConvertTo-Json -Compress) -join ' ')
        return
    }

    . (Join-Path $PSScriptRoot 'smoke-portal-scenarios.ps1')
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-portal-pixels.cs') -ReferencedAssemblies UIAutomationClient,UIAutomationTypes,WindowsBase,System.Core
    $release = if ($ReleasePath) { (Get-Item -LiteralPath $ReleasePath).FullName } else { Join-Path $repo 'src-tauri\target\x86_64-pc-windows-msvc\release\ClipEX.exe' }
    Assert-That ((Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash -ieq $ReleaseSha256) 'Release SHA-256 differs from approval'
    Copy-Item -LiteralPath $release -Destination $exe
    Assert-That ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ieq $ReleaseSha256) 'Isolated copy SHA-256 differs from approval'
    Write-Host "Release SHA-256=$ReleaseSha256"
    foreach ($p in Get-ProcessLinks) { $baseline[[int]$p.ProcessId] = $p.CreationDate }
    $regular = @(Get-Process -Name ClipEX -ErrorAction SilentlyContinue | Select-Object Id, StartTime)
    Write-Host "normal ClipEX baseline PID(s)=$($regular.Id -join ',') (never signaled or clicked)"
    @{ network_proxy = @{ mode = 'manual'; manual_url = $endpoint } } | ConvertTo-Json -Compress |
        Set-Content -LiteralPath $config -Encoding ASCII
    $appInfo = New-Start $exe '--isolated-media-smoke --portal-network-smoke'
    foreach ($key in @($appInfo.EnvironmentVariables.Keys)) {
        if ($key -match '^(CLIPEX_|WEBVIEW2_|HTTP_PROXY$|HTTPS_PROXY$|ALL_PROXY$|NO_PROXY$)') {
            $appInfo.EnvironmentVariables.Remove($key)
        }
    }
    $appInfo.EnvironmentVariables['CLIPEX_MEDIA_SMOKE_ROOT'] = $root
    $appInfo.EnvironmentVariables['CLIPEX_NETWORK_SMOKE_ROOT'] = $root
    $appInfo.EnvironmentVariables['APPDATA'] = Join-Path $root 'roaming'
    $appInfo.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $root 'local'
    foreach ($key in @('HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY')) {
        $appInfo.EnvironmentVariables[$key] = 'http://127.0.0.1:1'
    }
    $first = [Diagnostics.Process]::Start($appInfo)
    $lastUiPid = $first.Id
    $original = Await 'first isolated process' 12 { Get-OwnedProcesses | Where-Object ProcessId -EQ $first.Id }
    Confirm-AppArgs $original
    Wait-Ui $first.Id 'button' '素材浏览器'
    [PortalNetworkUi]::Activate($first.Id)
    [PortalNetworkUi]::PlaceWindow($first.Id)
    Confirm-Config 'manual' $endpoint
    $manualUrl = Open-TestPage $first.Id 'manual'
    Confirm-Route 'manual' $port
    $proof = Await 'fixed public CONNECT + bidirectional TLS traffic from manual Portal' 10 {
        Get-Events | Where-Object { $_.kind -eq 'tls_bytes' -and $_.up -gt 0 -and $_.down -ge 1024 } | Select-Object -First 1
    }
    Write-Host "manual proxy proof=$($proof | ConvertTo-Json -Compress)"
    Confirm-TestDocument $first.Id $manualUrl
    Confirm-PortalFrame $first.Id $portalBrowserPid 'first-navigation-manual' 'full'
    if ($FirstFrameOnly) { Write-Host 'PASS: first-frame diagnostic only'; return }
    Click-Ui $first.Id 'edit' '网址'
    [PortalNetworkUi]::NavigateFromEdit($first.Id, '网址', "https://example.com/?clipex-smoke=$name-blocked")
    Wait-Ui $first.Id 'button' '立即重试'
    Assert-That (@(Get-Events | Where-Object { $_.kind -eq 'denied' -and $_.control }).Count -ge 1) 'Fixture did not refuse the negative-control destination'
    Write-Host 'negative control: denied CONNECT and real navigation failure card'
    Click-Ui $first.Id 'button' '返回素材库' -HostOnly
    Wait-Ui $first.Id 'button' '素材浏览器'
    Click-Ui $first.Id 'button' '设置'
    Click-Ui $first.Id 'tab' '网络代理'
    Click-Ui $first.Id 'radio' '^显式直连'
    Click-Ui $first.Id 'button' '保存并立即重启'
    $restarted = Await 'replacement isolated ClipEX process and old PID exit' 35 {
        if ($first.HasExited) { Get-OwnedProcesses | Where-Object { $_.ExecutablePath -ieq $exe -and $_.ProcessId -ne $first.Id } | Select-Object -First 1 }
    }
    Assert-That ($first.ExitCode -eq 0 -and $original.CreationDate -lt $restarted.CreationDate) 'Old process did not exit normally or new process is not a real replacement'
    $lastUiPid = [int]$restarted.ProcessId
    $second = [Diagnostics.Process]::GetProcessById($lastUiPid)
    $null = $second.Handle # Keep a process handle so exit code survives PID removal.
    Confirm-AppArgs $restarted
    Confirm-Config 'direct' ''
    Wait-Ui $lastUiPid 'button' '素材浏览器'
    [PortalNetworkUi]::Activate($lastUiPid)
    [PortalNetworkUi]::PlaceWindow($lastUiPid)
    $oldConnects = @(Get-Events | Where-Object kind -EQ 'upstream_connected').Count
    $directUrl = Open-TestPage $lastUiPid 'direct'
    Confirm-Route 'direct' $port
    Confirm-TestDocument $lastUiPid $directUrl
    Confirm-PortalFrame $lastUiPid $portalBrowserPid 'first-navigation-direct' 'full'
    Assert-That (@(Get-Events | Where-Object kind -EQ 'upstream_connected').Count -eq $oldConnects) 'Direct navigation still used manual proxy'
    Write-Host "direct: manual proxy upstream CONNECT count unchanged ($oldConnects)"
    Invoke-PortalScenarios $lastUiPid $portalBrowserPid $directUrl
    Click-Ui $lastUiPid 'button' '设置'
    $active = @(Get-OwnedProcesses)
    Assert-That (@($active | Where-Object Name -EQ 'msedgewebview2.exe').Count -ge 1) 'Exit proof has no owned WebView2 processes'
    Write-Host "owned before exit: $(Describe-Tree $active)"
    Click-Ui $lastUiPid 'button' '彻底退出 ClipEX'
    Confirm-Clean 'normal quit'
    Assert-That ($second.WaitForExit(3000)) 'Replacement process did not signal exit'
    Write-Host ('quit PID={0}, exit code={1} (0x{1:X8})' -f $lastUiPid, $second.ExitCode)
    Assert-That ($second.ExitCode -eq 0) "Replacement process exited with code $($second.ExitCode)"
    foreach ($p in $regular) {
        $still = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
        Assert-That ($still -and $still.StartTime -eq $p.StartTime) "Normal ClipEX baseline PID $($p.Id) not unchanged"
    }
    Write-Host 'PASS: public HTTPS via manual proxy and explicit direct, real UI restart, verified pixel/HWND lifecycle, physical resize and return, normal process-tree exit'
} catch {
    if ($lastUiPid -and (Get-Process -Id $lastUiPid -ErrorAction SilentlyContinue)) {
        try { Write-Host ('isolated UI on failure: ' + [PortalNetworkUi]::Dump($lastUiPid)) } catch { }
    }
    if ($created) { Write-Host "owned on failure: $(Describe-Tree @(Get-OwnedProcesses))" }
    throw
} finally {
    if ($created) {
        try {
            if ($first) {
                foreach ($p in @(Get-OwnedProcesses | Sort-Object @{Expression = { $_.ExecutablePath -ieq $exe }; Descending = $true})) {
                    $current = Get-CimInstance Win32_Process -Filter "ProcessId=$($p.ProcessId)" -Property CreationDate
                    if ($current -and $current.CreationDate -eq $p.CreationDate) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
                }
                Confirm-Clean 'final cleanup'
            }
        } finally {
            if ($proxy -and !$proxy.HasExited) { $proxy.Kill(); Assert-That ($proxy.WaitForExit(5000)) 'Proxy cleanup timed out' }
            $item = Get-Item -LiteralPath $root -Force
            Assert-That ($item.FullName -ceq $root -and $item.Parent.FullName -ieq $temp -and $item.Name -ceq $name -and
                !($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) 'Refusing to remove unexpected path'
            $null = Await 'isolated temporary files are removed' 12 {
                Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
                !(Test-Path -LiteralPath $root)
            }
            Write-Host 'isolated temporary files and loopback proxy removed'
        }
    }
}
