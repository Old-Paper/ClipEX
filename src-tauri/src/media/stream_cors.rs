// 职责：仅为受信 ClipEX 页面启用令牌化媒体响应的匿名 CORS。
// 输入：通过回环请求解析限额的 HTTP Origin 字段。
// 输出：静态允许头或仅含 Vary 的头；不反射外部来源。
const NO_ORIGIN: &str = "Vary: Origin\r\n";

pub(super) fn response_headers(request: &str) -> &'static str {
    let mut origins = request.split("\r\n").skip(1).filter_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("origin").then_some(value.trim())
    });
    let origin = origins.next();
    if origins.next().is_some() {
        return NO_ORIGIN;
    }
    match origin {
        Some("http://tauri.localhost") => {
            "Vary: Origin\r\nAccess-Control-Allow-Origin: http://tauri.localhost\r\n"
        }
        Some("https://tauri.localhost") => {
            "Vary: Origin\r\nAccess-Control-Allow-Origin: https://tauri.localhost\r\n"
        }
        Some("http://localhost:1420") if cfg!(debug_assertions) => {
            "Vary: Origin\r\nAccess-Control-Allow-Origin: http://localhost:1420\r\n"
        }
        _ => NO_ORIGIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_exact_single_app_origin() {
        let headers = |origin| response_headers(&format!("GET /media HTTP/1.1\r\n{origin}"));
        assert!(headers("oRiGiN: http://tauri.localhost")
            .contains("Allow-Origin: http://tauri.localhost"));
        for untrusted in [
            "Host: 127.0.0.1",
            "Origin: null",
            "Origin: http://tauri.localhost.evil.invalid",
            "Origin: http://tauri.localhost\r\nOrigin: https://evil.invalid",
        ] {
            assert_eq!(headers(untrusted), NO_ORIGIN);
        }
    }
}
