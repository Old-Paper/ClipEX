// 职责：裁剪正文 CSS 视口至主窗客户区物理坐标。
// 输入：已确认活动标签的最新布局、主窗 DPI 及遮挡标记。
// 输出：安全的原生宿主矩形和实际可见状态。
use crate::{
    models::{IpcError, PortalDiagnostic, PortalViewport},
    portal::{
        diagnostics::{io, issue},
        webview_win::Native,
    },
};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

pub(super) fn validate(viewport: PortalViewport) -> Result<(), IpcError> {
    if viewport.valid() {
        Ok(())
    } else {
        Err(IpcError::new("portal_bad_viewport", "浏览器正文区域无效。"))
    }
}

pub(super) fn layout(
    app: &AppHandle,
    view: &Native,
    rect: PortalViewport,
    hidden: bool,
) -> Result<bool, PortalDiagnostic> {
    view.visibility(false)?;
    if hidden || !rect.valid() {
        return Ok(false);
    }
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| issue("viewport", "missing_main", "主窗口已关闭。"))?;
    let hwnd = window
        .hwnd()
        .map_err(|e| issue("viewport", "main_handle", &e.to_string()))?;
    let scale = window
        .scale_factor()
        .map_err(|e| issue("viewport", "scale_factor", &e.to_string()))?;
    if !scale.is_finite() || scale <= 0. {
        return Ok(false);
    }
    let mut client = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd.0.cast(), &mut client) } == 0 {
        return Err(io("viewport", std::io::Error::last_os_error()));
    }
    let edge = |val: f64, max: i32| (val * scale).round().clamp(0., f64::from(max.max(0))) as i32;
    let bounds = RECT {
        left: edge(rect.x, client.right),
        top: edge(rect.y, client.bottom),
        right: edge(rect.x + rect.width, client.right),
        bottom: edge(rect.y + rect.height, client.bottom),
    };
    if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
        return Ok(false);
    }
    view.layout(bounds)?;
    view.visibility(true)?;
    Ok(true)
}
