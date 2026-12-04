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
    let server = read(config.0.lpszProxy)?;
    let pac = read(config.0.lpszAutoConfigUrl)?;
    from_system_values(server.as_deref(), config.0.fAutoDetect != 0, pac.as_deref())
}

#[cfg(any(windows, test))]
fn from_system_values(server: Option<&str>, auto: bool, pac: Option<&str>) -> Result<ResolvedProxy, ProxyError> {
    // A configured static endpoint wins. Do not execute PAC or discover a WPAD server.
    if let Some(server) = server {
        return super::parse_system(server);
    }
    if auto || pac.is_some_and(|url| !url.trim().is_empty()) {
        return Err(ProxyError::AutomaticProxy);
    }
    Ok(ResolvedProxy::direct())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_then_automatic_only_then_no_proxy_are_distinct() {
        let static_route = from_system_values(Some("http=one:81;https=two:82"), true, Some("pac")).unwrap();
        assert_eq!(static_route.child_proxies(), (Some("http://one:81"), Some("http://two:82")));
        for (auto, pac) in [(true, None), (false, Some("pac"))] {
            assert!(matches!(from_system_values(None, auto, pac), Err(ProxyError::AutomaticProxy)));
        }
        assert!(matches!(from_system_values(Some(" "), false, None), Err(ProxyError::SystemSettings)));
        assert_eq!(from_system_values(None, false, None).unwrap().child_proxies(), (None, None));
    }
}

#[cfg(not(windows))]
pub(super) fn windows_proxy() -> Result<ResolvedProxy, ProxyError> {
    Err(ProxyError::SystemSettings)
}
