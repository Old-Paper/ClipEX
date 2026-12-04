# 职责：在验证的隔离窗口导航两站，记录无障碍树，对满足条件的快存按钮至多操作一次。
# 输入：隔离进程路径；不开放 CDP，不伪造物理输入，不替代原生授权。
# 输出：每站的可见文档、登录/限流/网络错误或当前只读观察结果。
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$u = [System.Windows.Automation.AutomationElement]
$t = [System.Windows.Automation.ControlType]
$sub = [System.Windows.Automation.TreeScope]::Descendants
function Find-By($elem,$prop,$value) {
    $cond = New-Object System.Windows.Automation.PropertyCondition($prop,$value)
    $elem.FindAll($sub,$cond)
}
$until = [DateTime]::UtcNow.AddSeconds(40)
do {
    $p = Get-Process -Name ClipEX -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($p) { break }; Start-Sleep -Milliseconds 300
} while ([DateTime]::UtcNow -lt $until)
if (!$p) { throw 'No verified application window.' }
$window = $u::FromHandle($p.MainWindowHandle)
$condPid = New-Object System.Windows.Automation.PropertyCondition($u::ProcessIdProperty,[int]$p.Id)
function Get-Docs { Find-By $window $u::ControlTypeProperty $t::Document }
# Before any remote view exists, bind the original host document by a distinctive exact button.
function Find-Button($doc,$name) {
    @(Find-By $doc $u::NameProperty $name) | Where-Object { $_.Current.ControlType -eq $t::Button -and $_.Current.IsEnabled -and !$_.Current.IsOffscreen } | Select-Object -First 1
}
$until = [DateTime]::UtcNow.AddSeconds(22)
do {
    $p.Refresh()
    $window = $u::FromHandle($p.MainWindowHandle)
    $apps = @($u::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children,$condPid))
    if ($apps.Count) { $window = $apps | Sort-Object { $_.Current.Name -eq 'ClipEX' } -Descending | Select-Object -First 1 }
    $mainDoc = @(Get-Docs) | Where-Object { Find-Button $_ '素材浏览器' } | Select-Object -Last 1
    if ($mainDoc) { break }; Start-Sleep -Milliseconds 300
} while ([DateTime]::UtcNow -lt $until)
if (!$mainDoc) {
    Write-Output "window=$($window.Current.Name) pid=$($p.Id) HWND=$($p.MainWindowHandle)"
    @($window.FindAll($sub,[System.Windows.Automation.Condition]::TrueCondition)) | Select-Object -First 45 | ForEach-Object { Write-Output "host_node=$($_.Current.ControlType.ProgrammaticName) / $($_.Current.Name) / $($_.Current.ClassName)" }
    throw 'Host accessible document unavailable.'
}
$mainId = ($mainDoc.GetRuntimeId() -join ',')
function Invoke-Host([string]$name) {
    if ($name -notin '素材浏览器','新建标签页','MyInstants','Pinterest','展开 FixtureLibrary','Saved','Saved 0','FixtureLibrary') { throw 'Not a fixed host navigation control.' }
    $deadline = [DateTime]::UtcNow.AddSeconds(7)
    do {
        $b = Find-Button $mainDoc $name
        if ($b) { break }; Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    if (!$b) { throw "Host button missing: $name" }
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $node = $b
    do { $node = $walker.GetParent($node) } while ($node -and $node.Current.ControlType -ne $t::Document)
    if (!$node -or ($node.GetRuntimeId() -join ',') -ne $mainId) { throw 'Not a control of the original host document.' }
    $pat = $null
    Write-Output "host_action=$name patterns=$($b.GetSupportedPatterns().ProgrammaticName -join ',')"
    if ($b.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$pat)) { $pat.Invoke(); return }
    if ($b.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pat)) { $pat.Select(); return }
    if ($b.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern,[ref]$pat)) { $pat.Toggle(); return }
    if ($b.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern,[ref]$pat)) { $pat.Expand(); return }
    throw "No accessible action on host button: $name"
}
function Scrub([string]$text) {
    $s = ($text -replace 'https?://\S+','[url]' -replace '[\w.+-]+@[\w.-]+','[email]' -replace '\s+',' ').Trim()
    $s.Substring(0,[Math]::Min(110,$s.Length))
}
if (Find-Button $mainDoc 'FixtureLibrary') { Invoke-Host 'FixtureLibrary'; Start-Sleep -Milliseconds 600 }
if (Find-Button $mainDoc '展开 FixtureLibrary') { Invoke-Host '展开 FixtureLibrary'; Start-Sleep -Milliseconds 550 }
$folder = @('Saved','Saved 0') | Where-Object { Find-Button $mainDoc $_ } | Select-Object -First 1
if ($folder) { Invoke-Host $folder; Write-Output 'host_selected=Saved' } else { Write-Output 'host_selected=temporary_library_root' }
Invoke-Host '素材浏览器'
foreach ($site in 'MyInstants','Pinterest') {
    try {
        if ($site -eq 'Pinterest') { Invoke-Host '新建标签页' }
        Invoke-Host $site
        $deadline = [DateTime]::UtcNow.AddSeconds(22)
        do {
            Start-Sleep -Milliseconds 900
            $docs = @(Get-Docs | Where-Object { ($_.GetRuntimeId() -join ',') -ne $mainId -and !$_.Current.IsOffscreen })
            $doc = $docs | Where-Object { $_.Current.Name -and $_.Current.Name -ne 'about:blank' } | Select-Object -Last 1
        } while (!$doc -and [DateTime]::UtcNow -lt $deadline)
        if (!$doc) {
            $hostText = @(Find-By $mainDoc $u::ControlTypeProperty $t::Text | ForEach-Object { if ($_.Current.Name -and !$_.Current.IsOffscreen) { Scrub $_.Current.Name } } | Select-Object -Unique -First 35)
            $hostButtons = @(Find-By $mainDoc $u::ControlTypeProperty $t::Button | ForEach-Object { if ($_.Current.Name -and !$_.Current.IsOffscreen) { Scrub $_.Current.Name } } | Select-Object -Unique -First 25)
            [ordered]@{site=$site;remote_document='unavailable'; host_text=$hostText;host_buttons=$hostButtons} | ConvertTo-Json -Compress
            continue
        }
        Start-Sleep -Seconds 3
        $title = Scrub $doc.Current.Name
        $lines = @(Find-By $doc $u::ControlTypeProperty $t::Text | ForEach-Object { if (!$_.Current.IsOffscreen -and $_.Current.Name) { Scrub $_.Current.Name } } | Select-Object -Unique -First 16)
        $buttons = @(Find-By $doc $u::ControlTypeProperty $t::Button | ForEach-Object { if (!$_.Current.IsOffscreen -and $_.Current.Name) { Scrub $_.Current.Name } } | Select-Object -Unique -First 10)
        $quickName = if ($site -eq 'Pinterest') { '保存 Pin 到 ClipEX' } else { '保存音效到 ClipEX' }
        $quick = Find-Button $doc $quickName
        $wall = (($lines + $buttons + $title) -join ' ') -match 'verify you are human|rate limit|request blocked|access denied|无法访问|too many requests|captcha|ERR_[A-Z_]+|登录以继续|log in to continue|sign in to continue'
        $attempt = 'unavailable_or_not_enabled'
        if ($wall) { $attempt = 'blocked_page_no_input' }
        elseif ($quick) {
            # Accessibility Invoke only; do not fake physical input, bridge messages, gestures, or retry if denied.
            $quick.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            $attempt = 'ordinary_accessible_invoke_once'
            Start-Sleep -Seconds 3
        }
        $receipt = @(Find-By $doc $u::ControlTypeProperty $t::Text | ForEach-Object { if (!$_.Current.IsOffscreen -and $_.Current.Name -match '已保存|保存失败|手势|点击|授权|重试') { Scrub $_.Current.Name } } | Select-Object -Unique -First 4)
        [ordered]@{site=$site; observed_at=[datetime]::UtcNow.ToString('o'); document=$title; text=$lines; buttons=$buttons; attempt=$attempt; receipt=$receipt} | ConvertTo-Json -Compress
    } catch { Write-Output "$site observation_error=$(Scrub $_.Exception.Message)" }
}
