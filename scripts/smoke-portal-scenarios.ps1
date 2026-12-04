# 职责：以同一隔离进程的原生 HWND、桌面像素和页面正文联合验收素材浏览器。
# 输入：入口已验证的应用与浏览器 PID、固定公网正文标志、当前 UI 场景。
# 输出：逐场景的测量 JSON；布局、字墨、遮挡等任一不符均失败退出。
function Confirm-TestDocument([int]$appPid, [string]$url) {
    try {
        Write-Host (Await "remote page text and active URL: $marker" 45 {
            [PortalNetworkUi]::Page($appPid, $marker, $url)
        })
    } catch {
        # Text/UIA can itself be unavailable when a native surface is hidden. Preserve the HWND/pixel evidence anyway.
        $lastFrame = [PortalPixels]::Capture($appPid, $portalBrowserPid, 'full', $marker, 'FFFFFF')
        Write-Host ('FRAME document-timeout ' + ($lastFrame | ConvertTo-Json -Depth 9 -Compress))
        throw
    }
}

function Confirm-PortalFrame([int]$appPid, [int]$browserPid, [string]$stage, [string]$mode) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $firstSample = $true
    $consecutive = 0
    do {
        $sample = [PortalPixels]::Capture($appPid, $browserPid, $mode, $marker, 'FFFFFF')
        if ($sample.Pass) { $consecutive++ } else { $consecutive = 0 }
        if ($firstSample -or $consecutive -eq 2 -or $watch.Elapsed.TotalSeconds -ge 12) {
            Write-Host ("FRAME {0} elapsed_ms={1} stable={2}/2 {3}" -f $stage, $watch.ElapsedMilliseconds, $consecutive, ($sample | ConvertTo-Json -Depth 9 -Compress))
        }
        $firstSample = $false
        if ($consecutive -eq 2) { return }
        if ($watch.Elapsed.TotalSeconds -ge 12) { break }
        Start-Sleep -Milliseconds 250
    } while ($true)
    throw "Desktop frame failed ($stage/$mode): $($sample.Failures -join '; ')"
}

function Invoke-PortalScenarios([int]$appPid, [int]$browserPid, [string]$url) {
    Write-Host ([PortalNetworkUi]::Zoom($appPid, $true))
    Confirm-PortalFrame $appPid $browserPid 'maximized' 'full'
    Write-Host ([PortalNetworkUi]::Zoom($appPid, $false))
    Confirm-PortalFrame $appPid $browserPid 'restored' 'full'
    Write-Host ([PortalNetworkUi]::DragEdge($appPid))
    Confirm-PortalFrame $appPid $browserPid 'physical-edge-drag' 'full'
    Click-Ui $appPid 'button' '浏览器设置' -HostOnly
    Wait-Ui $appPid 'button' '关闭浏览器设置'
    Confirm-PortalFrame $appPid $browserPid 'native-hidden-for-settings' 'settings'
    Click-Ui $appPid 'button' '关闭浏览器设置' -HostOnly
    Confirm-PortalFrame $appPid $browserPid 'settings-dismissed' 'full'
    Click-Ui $appPid 'button' '^素材嗅探（' -HostOnly
    Wait-Ui $appPid 'button' '关闭嗅探抽屉'
    Confirm-PortalFrame $appPid $browserPid 'drawer-and-constrained-page' 'drawer'
    Click-Ui $appPid 'button' '关闭嗅探抽屉' -HostOnly
    Confirm-PortalFrame $appPid $browserPid 'drawer-dismissed' 'full'
    Write-Host ([PortalNetworkUi]::Narrow($appPid))
    Confirm-PortalFrame $appPid $browserPid 'narrow' 'full'
    Click-Ui $appPid 'button' '返回素材库' -HostOnly
    Wait-Ui $appPid 'button' '素材浏览器'
    Assert-That (![PortalNetworkUi]::Visible($appPid, 'button', '返回素材库')) 'Physical return did not leave native Portal'
    Confirm-PortalFrame $appPid $browserPid 'returned-to-library' 'library'
    Click-Ui $appPid 'button' '素材浏览器' -HostOnly
    Wait-Ui $appPid 'button' '返回素材库'
    # Sleeping the workspace may recreate the isolated browser; resolve its PID and verify the exact new route again.
    Confirm-Route 'direct' $port
    Confirm-TestDocument $appPid $url
    Confirm-PortalFrame $appPid $script:portalBrowserPid 'reentry' 'full'
    Click-Ui $appPid 'button' '返回素材库' -HostOnly
    Wait-Ui $appPid 'button' '素材浏览器'
}
