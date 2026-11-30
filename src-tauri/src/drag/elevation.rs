// 职责：只读检测 ClipEX 进程是否以管理员（提升令牌）运行，供 UIPI 拖放失败时给出排查提示。
// 输入：当前进程令牌的 TokenElevation 信息（Windows）；其他平台恒为 false。
// 输出：进程生命周期内缓存的布尔值；不弹窗、不修改令牌或权限。
use std::sync::OnceLock;

/// Elevated and non-elevated processes run at different integrity levels; Windows UIPI then
/// silently blocks OLE drag-and-drop between them (e.g. elevated ClipEX → normal Premiere Pro).
pub fn is_process_elevated() -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(query_elevation)
}

#[cfg(windows)]
fn query_elevation() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = std::ptr::null_mut();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    // SAFETY: the pseudo process handle needs no closing; the token handle is closed exactly once
    // after a successful open, and the output buffer is a correctly sized TOKEN_ELEVATION.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
fn query_elevation() -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn elevation_probe_is_stable_and_cached() {
        let first = super::is_process_elevated();
        assert_eq!(first, super::is_process_elevated());
        assert_eq!(first, super::query_elevation());
    }
}
