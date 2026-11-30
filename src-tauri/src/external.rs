// 职责：用系统默认程序打开已验证的受管素材或已存来源 URL，不经命令行解释器。
// 输入：素材 UUID、应用数据目录和 AppDb 的在线路径或版权来源查询。
// 输出：仅经过校验的本地媒体路径、目录或 HTTP(S) 绝对 URL 交给系统。
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::db::AppDb;
use crate::models::{validate_source_url, IpcError, MediaType};

/// Resolve the asset through the same verified online-path logic as previews.
/// Non-media entries (executables, scripts, shortcuts) are refused so "open" never runs code.
pub fn external_open_target(
    db: &AppDb,
    data_dir: &Path,
    asset_id: &str,
) -> Result<PathBuf, IpcError> {
    let info = db.resolve_asset_path(asset_id, data_dir)?;
    match info.card.media_type {
        Some(MediaType::Image | MediaType::Video | MediaType::Audio) => {
            Ok(PathBuf::from(info.abs_path))
        }
        _ => Err(IpcError::new(
            "unsupported_type",
            "Only image, video and audio assets can be opened with the system viewer.",
        )),
    }
}

pub fn open_asset_external(db: &AppDb, data_dir: &Path, asset_id: &str) -> Result<(), IpcError> {
    let target = external_open_target(db, data_dir, asset_id)?;
    launch_default(&shell_path(&target))
}

pub fn asset_source_url_target(db: &AppDb, asset_id: &str) -> Result<url::Url, IpcError> {
    let raw = db
        .stored_asset_source_url(asset_id)?
        .filter(|raw| !raw.is_empty());
    validate_source_url(raw.as_deref().ok_or_else(|| {
        IpcError::new("missing_source_url", "This asset has no saved source URL.")
    })?)
}

pub(crate) fn open_asset_source_url(db: &AppDb, asset_id: &str) -> Result<(), IpcError> {
    let url = asset_source_url_target(db, asset_id)?;
    shell_open(OsStr::new(url.as_str()), None).map_err(|_| {
        IpcError::new(
            "open_failed",
            "The system could not open the saved source URL.",
        )
    })
}

pub(crate) fn open_youtube_audio_library() -> Result<(), IpcError> {
    open_https_url("https://studio.youtube.com/channel/UC/music")
}

pub(crate) fn open_https_url(official_url: &'static str) -> Result<(), IpcError> {
    let url = validate_source_url(official_url)?;
    if url.scheme() != "https" {
        return Err(IpcError::new("invalid_url", "仅允许打开 HTTPS 官网。"));
    }
    shell_open(OsStr::new(url.as_str()), None)
}

pub(crate) fn reveal_verified_folder(path: &Path) -> Result<(), IpcError> {
    launch_default(&shell_path(path))
}

fn launch_default(path: &Path) -> Result<(), IpcError> {
    shell_open(path.as_os_str(), path.parent().map(Path::as_os_str))
}

/// Shell APIs do not accept `\\?\` verbatim prefixes; convert canonical paths back to
/// their ordinary drive or UNC spelling without re-resolving them.
pub(crate) fn shell_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

#[cfg(windows)]
fn shell_open(target: &OsStr, directory: Option<&OsStr>) -> Result<(), IpcError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }
    let file = wide(target);
    let verb = wide(OsStr::new("open"));
    let directory = directory.map(wide);
    let directory_ptr = directory
        .as_ref()
        .map_or(std::ptr::null(), |dir| dir.as_ptr());
    // SAFETY: all strings are NUL-terminated UTF-16 buffers that outlive the call; COM is
    // initialised per call on this worker thread and balanced only when initialisation succeeded.
    let code = unsafe {
        let init = CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as _,
        );
        let result = ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            directory_ptr,
            SW_SHOWNORMAL,
        );
        if init >= 0 {
            CoUninitialize();
        }
        result as isize
    };
    // ShellExecuteW reports success with a value greater than 32.
    if code > 32 {
        Ok(())
    } else {
        Err(IpcError::new(
            "open_failed",
            format!("The system could not open the file (code {code})."),
        ))
    }
}

#[cfg(not(windows))]
fn shell_open(_target: &OsStr, _directory: Option<&OsStr>) -> Result<(), IpcError> {
    Err(IpcError::new(
        "unsupported_platform",
        "Opening with the system viewer is only implemented on Windows.",
    ))
}

#[cfg(test)]
mod tests {
    use super::shell_path;
    use std::path::{Path, PathBuf};

    #[test]
    fn verbatim_prefixes_are_converted_for_the_shell() {
        for (raw, expected) in [
            (r"\\?\C:\Media\a.mp4", r"C:\Media\a.mp4"),
            (r"\\?\UNC\host\share\a.mp4", r"\\host\share\a.mp4"),
            (r"C:\Media\a.mp4", r"C:\Media\a.mp4"),
            (r"\\?\Volume{x}\a.mp4", r"\\?\Volume{x}\a.mp4"),
        ] {
            assert_eq!(shell_path(Path::new(raw)), PathBuf::from(expected), "{raw}");
        }
    }
}
