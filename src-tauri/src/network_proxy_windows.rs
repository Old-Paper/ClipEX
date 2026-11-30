// 职责：通过 WinHTTP 读取当前 Windows 用户的静态代理设置。
// 输入：系统返回的代理服务器及 PAC/WPAD 标记，不发起网络探测。
// 输出：明确的代理路由或不包含系统配置值的错误。
use super::{ProxyError, ResolvedProxy};

#[cfg(windows)]
pub(super) fn windows_proxy() -> Result<ResolvedProxy, ProxyError> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        Networking::WinHttp::{
            WinHttpGetIEProxyConfigForCurrentUser, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG,
        },
    };

    struct Owned(WINHTTP_CURRENT_USER_IE_PROXY_CONFIG);
    impl Drop for Owned {
        fn drop(&mut self) {
            for ptr in [
                self.0.lpszAutoConfigUrl,
                self.0.lpszProxy,
                self.0.lpszProxyBypass,
            ] {
                if !ptr.is_null() {
                    // SAFETY: WinHTTP allocates each non-null returned string with GlobalAlloc.
                    unsafe {
                        GlobalFree(ptr.cast());
                    }
                }
            }
        }
    }

    let mut config = Owned(WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default());
    // SAFETY: config is writable for the call; Owned releases the API's strings.
    if unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config.0) } == 0 {
        return Err(ProxyError::SystemSettings);
    }
    let read = |ptr: *const u16| -> Result<Option<String>, ProxyError> {
        if ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: WinHTTP returns NUL-terminated buffers. The first NUL ends all reads.
        let mut len = 0;
        while len < 8192 && unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        if len == 8192 {
            return Err(ProxyError::SystemSettings);
        }
        String::from_utf16(unsafe { std::slice::from_raw_parts(ptr, len) })
            .map(Some)
            .map_err(|_| ProxyError::SystemSettings)
    };
    if let Some(server) = read(config.0.lpszProxy)? {
        return super::parse_system(&server);
    }
    if config.0.fAutoDetect != 0
        || read(config.0.lpszAutoConfigUrl)?.is_some_and(|url| !url.trim().is_empty())
    {
        return Err(ProxyError::AutomaticProxy);
    }
    Ok(ResolvedProxy::direct())
}

#[cfg(not(windows))]
pub(super) fn windows_proxy() -> Result<ResolvedProxy, ProxyError> {
    Err(ProxyError::SystemSettings)
}
