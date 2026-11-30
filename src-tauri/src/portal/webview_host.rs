// 职责：在主界面上方管理一个仅占素材网正文矩形的 Win32 子窗口。
// 输入：主窗口 HWND、已裁剪的物理像素矩形、当前可见性。
// 输出：由当前 STA 独占的 WebView2 宿主及可诊断的 Win32 操作。
use std::{cell::Cell, ptr};

use windows::{
    core::Error,
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::{
            DestroyWindow, IsWindow, SetWindowPos, HWND_TOP, SWP_HIDEWINDOW, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE},
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, RegisterClassW, GWLP_HINSTANCE,
        WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    },
};

use crate::{
    models::PortalDiagnostic,
    portal::diagnostics::{hresult, warning},
};

const CLASS: windows::core::PCWSTR = windows::core::w!("ClipEXPortalHost");

pub(super) struct Host(Cell<HWND>);

impl Host {
    pub(super) fn create(parent: HWND) -> Result<Self, PortalDiagnostic> {
        unsafe {
            let instance = GetWindowLongPtrW(parent.0, GWLP_HINSTANCE) as HINSTANCE;
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: instance,
                lpszClassName: CLASS.0,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(hresult("host_class", Error::from_thread()));
            }
            let hwnd = CreateWindowExW(
                0,
                CLASS.0,
                ptr::null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                parent.0,
                ptr::null_mut(),
                instance,
                ptr::null(),
            );
            if hwnd.is_null() {
                return Err(hresult("host_create", Error::from_thread()));
            }
            Ok(Self(Cell::new(HWND(hwnd))))
        }
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.0.get()
    }

    pub(super) fn layout(&self, rect: RECT) -> Result<(), PortalDiagnostic> {
        unsafe {
            SetWindowPos(
                self.hwnd(),
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
        .map_err(|error| hresult("host_bounds", error))
    }

    pub(super) fn visibility(&self, show: bool) -> Result<(), PortalDiagnostic> {
        // A sibling HWND cannot be raised by DOM z-index. Raise only our bounded child.
        let (after, flags) = if show {
            (Some(HWND_TOP), SWP_SHOWWINDOW)
        } else {
            (None, SWP_HIDEWINDOW | SWP_NOZORDER)
        };
        unsafe {
            SetWindowPos(
                self.hwnd(),
                after,
                0,
                0,
                0,
                0,
                flags | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
        }
        .map_err(|error| hresult("host_visibility", error))
    }

    pub(super) fn close(&self) {
        let hwnd = self.0.replace(HWND::default());
        // The main window may already have destroyed all descendants.
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            if let Err(error) = unsafe { DestroyWindow(hwnd) } {
                warning(&hresult("host_destroy", error));
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.close();
    }
}
