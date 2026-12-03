// 职责：在首航前核实实际浏览器进程使用的代理开关，拒绝托管路由覆盖。
// 输入：WebView2 浏览器 PID、已确定的参数与 Windows 只读策略状态。
// 输出：保守的许可结果，不记录用户参数、进程命令行或策略内容。
use std::ffi::OsString;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows_sys::Win32::System::Registry::*;
use crate::{models::PortalDiagnostic, portal::diagnostics::issue};

fn blocked() -> PortalDiagnostic {
    issue("browser_egress", "browser_route_unverified", "无法确认 WebView2 实际使用受限出口。请检查浏览器路由和托管策略。")
}

pub(super) fn browser_command(view: &ICoreWebView2) -> Result<Vec<OsString>, PortalDiagnostic> {
    let mut pid = 0;
    unsafe { view.BrowserProcessId(&mut pid) }.map_err(|_| blocked())?;
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
    system.process(pid).map(|p| p.cmd().to_vec()).filter(|a| !a.is_empty()).ok_or_else(blocked)
}

pub(super) fn switches(args: &[OsString], expected: &[&str]) -> Result<(), PortalDiagnostic> {
    let mut seen = vec![false; expected.len()];
    for arg in args.iter().skip(1) {
        let text = arg.to_str().ok_or_else(blocked)?;
        let switch = text.to_ascii_lowercase();
        let key = switch.split('=').next().unwrap_or("");
        if let Some((index, want)) = expected.iter().enumerate().find(|(_, s)| s.split('=').next() == Some(key)) {
            if seen[index] || text != *want { return Err(blocked()); }
            seen[index] = true;
        } else if key.contains("proxy") || key.contains("host-resolv") || key.contains("host-rules")
            || key.contains("quic") || key.contains("webrtc-ip") || key == "--ignore-certificate-errors" {
            return Err(blocked());
        }
    }
    if seen.into_iter().all(|v| v) { Ok(()) } else { Err(blocked()) }
}

fn present(root: HKEY, path: &str, value: Option<&str>, wow: u32) -> Result<bool, PortalDiagnostic> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut handle = std::ptr::null_mut();
    let result = unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_QUERY_VALUE | wow, &mut handle) };
    if result == 2 || result == 3 { return Ok(false); }
    if result != 0 { return Err(blocked()); }
    let result = value.map_or(0, |s| unsafe {
        RegQueryValueExW(handle, wide(s).as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut())
    });
    unsafe { RegCloseKey(handle) };
    match result { 0 => Ok(true), 2 | 3 => Ok(false), _ => Err(blocked()) }
}

pub(super) fn no_managed_route() -> Result<(), PortalDiagnostic> {
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            for key in [r"SOFTWARE\Policies\Microsoft\Edge", r"SOFTWARE\Policies\Microsoft\Edge\Recommended",
                r"SOFTWARE\Policies\Microsoft\Edge\WebView2"] {
                for name in ["ProxySettings", "ProxyMode", "ProxyBypassList", "ProxyPacUrl", "ProxyServer",
                    "WebRtcIPHandling", "WebRtcLocalhostIpHandling", "QuicAllowed"] {
                    if present(root,key,Some(name),view)? || present(root,&format!("{key}\\{name}"),None,view)? {
                        return Err(blocked());
                    }
                }
            }
            for name in ["AdditionalBrowserArguments", "BrowserExecutableFolder"] {
                let path = format!(r"SOFTWARE\Policies\Microsoft\Edge\WebView2\{name}");
                if present(root,&path,None,view)? { return Err(blocked()); }
            }
        }
    }
    Ok(())
}
