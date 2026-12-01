// 职责：通过 Windows Shell 启动系统默认浏览器；不决定目标授权。
// 输入：调用模块已经按各自规则校验过的 HTTPS URL。
// 输出：仅报告启动是否成功，不打印 URL 或参数。
use url::Url;

#[cfg(windows)]
pub(crate) fn open_validated(url: &Url) -> Result<(), ()> {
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
    (result > 32).then_some(()).ok_or(())
}

#[cfg(not(windows))]
pub(crate) fn open_validated(_url: &Url) -> Result<(), ()> {
    Err(())
}
