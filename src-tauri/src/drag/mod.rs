// 职责：阶段 1 原生 OLE 拖出的入口：单会话重入锁，串联请求校验、CF_HDROP 编码与平台拖拽。
// 输入：前端提交的素材 UUID 列表、AppDb 在线路径解析、应用数据目录。
// 输出：去 `\\?\` 前缀并复验过的路径、DragSession 守卫与 DragEffect；Win32 细节在 ole/source 子模块。
use std::sync::atomic::{AtomicBool, Ordering};

use crate::models::{DragEffect, IpcError};

mod dropfiles;
mod elevation;
#[cfg(windows)]
mod ole;
#[cfg(windows)]
mod source;
mod validate;

pub use dropfiles::{encode_drop_files, DROPFILES_HEADER_LEN};
pub use elevation::is_process_elevated;
pub use validate::{normalize_ids, prepare_drag, shell_path_text, MAX_DRAG_ITEMS};

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// At most one native drag may be pending or running at a time. The guard is taken before any
/// validation so a double-fired pointer gesture cannot queue a second modal OLE loop.
#[derive(Debug)]
pub struct DragSession {
    _private: (),
}

impl DragSession {
    pub fn acquire() -> Result<Self, IpcError> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self { _private: () })
            .map_err(|_| IpcError::new("drag_busy", "Another drag operation is already running."))
    }
}

impl Drop for DragSession {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

/// Run the OLE drag on the calling thread. Must be invoked on the window's STA UI thread while
/// the primary mouse button is still held; returns `None` without dragging if it was released.
#[cfg(windows)]
pub fn run_native_drag(paths: &[String]) -> Result<DragEffect, IpcError> {
    ole::run_drag_with(paths, ole::primary_button_down)
}

#[cfg(not(windows))]
pub fn run_native_drag(_paths: &[String]) -> Result<DragEffect, IpcError> {
    Err(IpcError::new(
        "unsupported_platform",
        "Native file drag is only implemented on Windows.",
    ))
}

#[cfg(windows)]
pub fn copy_to_clipboard(paths: &[String]) -> Result<(), IpcError> {
    ole::copy_to_clipboard(paths)
}

#[cfg(not(windows))]
pub fn copy_to_clipboard(_paths: &[String]) -> Result<(), IpcError> {
    Err(IpcError::new("unsupported_platform", "仅 Windows 支持复制素材文件。"))
}

#[cfg(test)]
mod tests {
    use super::DragSession;

    #[test]
    fn only_one_drag_session_at_a_time() {
        let first = DragSession::acquire().unwrap();
        assert_eq!(DragSession::acquire().unwrap_err().code, "drag_busy");
        drop(first);
        let again = DragSession::acquire().expect("guard must be released on drop");
        drop(again);
        assert!(DragSession::acquire().is_ok());
    }
}
