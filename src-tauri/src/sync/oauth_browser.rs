// 职责：核验授权目标并在系统默认浏览器打开。
// 输入：刚为 Google Desktop OAuth 构造的 HTTPS URL。
// 输出：固定的浏览器错误，绝不回显 URL 或查询参数。
use url::Url;

use super::{OAuthError, AUTH_URL};

pub(super) fn open_google_browser(url: &Url) -> Result<(), OAuthError> {
    let base = Url::parse(AUTH_URL).map_err(|_| OAuthError::Browser)?;
    if url.origin() != base.origin()
        || url.path() != base.path()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(OAuthError::Browser);
    }
    shell_open(url)
}

#[cfg(windows)]
fn shell_open(url: &Url) -> Result<(), OAuthError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let verb: Vec<_> = "open".encode_utf16().chain([0]).collect();
    let target: Vec<_> = url.as_str().encode_utf16().chain([0]).collect();
    // SAFETY: terminated strings live across invocation; COM init is balanced on this worker.
    let result = unsafe {
        let init = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as _,
        );
        let result = ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
        if init >= 0 {
            CoUninitialize();
        }
        result as isize
    };
    (result > 32).then_some(()).ok_or(OAuthError::Browser)
}

#[cfg(not(windows))]
fn shell_open(_url: &Url) -> Result<(), OAuthError> {
    Err(OAuthError::Browser)
}
