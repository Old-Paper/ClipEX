// 职责：请求资源管理器定位已核验的在线素材，不打开原件。
// 输入：主窗口及素材 UUID；由 SQLite 解析当前原件路径。
// 输出：选中该文件的资源管理器窗口，或具名错误。
use std::path::Path;

use tauri::{AppHandle, WebviewWindow};

use crate::{media::still_contract::canonical_id, models::IpcError};

#[tauri::command]
pub(crate) async fn reveal_asset(
    app: AppHandle,
    window: WebviewWindow,
    asset_id: String,
) -> Result<(), IpcError> {
    if window.label() != "main" || canonical_id(&asset_id).is_none() {
        return Err(IpcError::new("asset_not_found", "无法定位该素材。"));
    }
    super::library::run_blocking(app, move |state| {
        let info = state.db.resolve_asset_path(&asset_id, &state.data_dir)?;
        reveal(Path::new(&info.abs_path))
    })
    .await
}

#[cfg(windows)]
fn reveal(path: &Path) -> Result<(), IpcError> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::{
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{ILCreateFromPathW, SHOpenFolderAndSelectItems},
    };

    let path = crate::external::shell_path(path);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: the UTF-16 buffer is NUL-terminated; the Shell PIDL is freed after use.
    let result = unsafe {
        let init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if init < 0 {
            return Err(IpcError::new("reveal_failed", "无法初始化资源管理器。"));
        }
        let item = ILCreateFromPathW(wide.as_ptr());
        let result = if item.is_null() {
            -1
        } else {
            // With zero relative PIDLs, the absolute file PIDL is itself selected.
            let hr = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            CoTaskMemFree(item.cast());
            hr
        };
        CoUninitialize();
        result
    };
    if result < 0 {
        Err(IpcError::new(
            "reveal_failed",
            "无法在资源管理器中定位该文件。",
        ))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn reveal(_path: &Path) -> Result<(), IpcError> {
    Err(IpcError::new(
        "unsupported_platform",
        "此平台不支持在资源管理器中定位。",
    ))
}
