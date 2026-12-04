// 职责：建立主窗客户区内的无装饰隐藏宿主，跟踪其销毁确认。
// 输入：所属标签、代次、主窗 HWND 及裁剪后的客户区物理坐标。
// 输出：唯一 WS_CHILD 宿主及可重入的布局/释放操作。
use super::{Context, Native};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, io, issue, warning},
        lifecycle,
    },
};
use tauri::{Manager, PhysicalPosition, PhysicalSize, Window, WindowBuilder, WindowEvent};
use windows::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOP, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW,
};

pub(super) fn label(ctx: &Context) -> String {
    format!("portal-host-{}-{}", ctx.tab_id, ctx.generation)
}

pub(super) fn create(ctx: &Context) -> Result<Window, PortalDiagnostic> {
    let parent = ctx
        .app
        .get_webview_window("main")
        .and_then(|w| w.hwnd().ok())
        .ok_or_else(|| issue("host_window", "missing_main", "主窗口已关闭。"))?;
    let host = WindowBuilder::new(&ctx.app, label(ctx))
        .parent_raw(parent)
        .inner_size(1., 1.)
        .decorations(false)
        // The child client must fill the measured rectangle without Tao's shadow insets.
        .shadow(false)
        .resizable(false)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .build()
        .map_err(|e| diagnostic("host_window", e))?;
    let identity = ctx.clone();
    host.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            lifecycle::host_destroyed(&identity);
        }
    });
    Ok(host)
}

pub(super) fn diagnostic(stage: &str, error: tauri::Error) -> PortalDiagnostic {
    issue(
        stage,
        "tauri_child",
        &format!("浏览器子视图操作失败：{error}"),
    )
}

pub(super) fn destroy(host: &Window) {
    if let Err(error) = host.destroy() {
        warning(&diagnostic("host_destroy", error));
    }
}

fn position(host: &Window, bounds: RECT, flags: u32) -> Result<(), PortalDiagnostic> {
    let hwnd = host.hwnd().map_err(|e| diagnostic("host_handle", e))?;
    let ok = unsafe {
        SetWindowPos(
            hwnd.0.cast(),
            HWND_TOP,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            flags | SWP_NOACTIVATE,
        )
    };
    if ok == 0 {
        return Err(io("host_position", std::io::Error::last_os_error()));
    }
    Ok(())
}

fn visibility(host: &Window, show: bool) -> Result<(), PortalDiagnostic> {
    // Only the clipped, active page goes above the full-client WRY sibling, without focus.
    let flag = if show {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW | SWP_NOZORDER
    };
    position(host, RECT::default(), flag | SWP_NOMOVE | SWP_NOSIZE)
}

impl Native {
    pub(in crate::portal) fn visibility(&self, show: bool) -> Result<(), PortalDiagnostic> {
        if !show {
            self.revoke_input();
            visibility(&self.host, false)?;
        }
        unsafe {
            self.audio
                .SetIsMuted(!show)
                .map_err(|e| hresult("set_muted", e))?;
            self.controller
                .SetIsVisible(show)
                .map_err(|e| hresult("set_visible", e))?;
        }
        if show {
            visibility(&self.host, true)?;
        }
        Ok(())
    }

    pub(in crate::portal) fn layout(&self, bounds: RECT) -> Result<(), PortalDiagnostic> {
        position(&self.host, bounds, SWP_NOZORDER)?;
        let size = PhysicalSize::new(
            (bounds.right - bounds.left) as u32,
            (bounds.bottom - bounds.top) as u32,
        );
        self.child
            .set_bounds(tauri::Rect {
                position: PhysicalPosition::new(0, 0).into(),
                size: size.into(),
            })
            .map_err(|e| diagnostic("child_bounds", e))?;
        unsafe { self.controller.NotifyParentWindowPositionChanged() }
            .map_err(|e| hresult("host_position_changed", e))
    }
}
