// 职责：生成可展示、无本地路径或网页地址的 WebView2 诊断。
// 输入：固定阶段名、Windows HRESULT、IO 状态和 WebErrorStatus。
// 输出：提交给主窗口的中文说明与保留原始状态码的日志。
use crate::models::{IpcError, PortalDiagnostic};

pub(super) fn issue(stage: &str, code: &str, message: &str) -> PortalDiagnostic {
    PortalDiagnostic {
        stage: stage.into(),
        code: code.into(),
        message: message.into(),
    }
}

pub(super) fn hresult(stage: &str, error: windows::core::Error) -> PortalDiagnostic {
    from_hresult(stage, error.code().0)
}

fn from_hresult(stage: &str, code: i32) -> PortalDiagnostic {
    let message = match stage {
        "environment_create" => {
            "无法启动 WebView2。请检查 Microsoft Edge WebView2 Runtime 是否已安装或需要修复。"
        }
        "controller_create" => "无法创建网页视图。请检查 WebView2 Runtime 和 Windows 用户权限。",
        "init_script" => "无法安装网页初始化脚本。请重试或更新 WebView2 Runtime。",
        "host_class" | "host_create" => "无法创建素材网原生宿主窗口。请重试。",
        "host_bounds" | "set_bounds" => "无法调整网页视口。请重试。",
        "host_visibility" | "set_visible" => "无法显示或隐藏网页视图。请重试。",
        "set_muted" => "无法切换网页静音状态。",
        stage if stage.starts_with("profile_") => {
            "无法验证独立浏览器数据目录。请检查用户目录权限和 WebView2 数据目录策略。"
        }
        _ => "素材网浏览器操作失败。请重试或更新 WebView2 Runtime。",
    };
    issue(stage, &format!("0x{:08X}", code as u32), message)
}

pub(super) fn io(stage: &str, error: std::io::Error) -> PortalDiagnostic {
    match error.raw_os_error() {
        Some(code) if code > 0 => {
            from_hresult(stage, ((code as u32 & 0xFFFF) | 0x8007_0000) as i32)
        }
        Some(code) => from_hresult(stage, code),
        None => issue(
            stage,
            "io_error",
            "无法准备独立浏览器数据目录。请检查用户目录权限。",
        ),
    }
}

pub(super) fn navigation(status: i32) -> PortalDiagnostic {
    let (name, cause) = match status {
        0 => (
            "UNKNOWN",
            "网页加载失败，原因未知。请检查网络或全局网络代理。",
        ),
        1 => (
            "CERTIFICATE_COMMON_NAME_IS_INCORRECT",
            "网站证书与域名不匹配。",
        ),
        2 => (
            "CERTIFICATE_EXPIRED",
            "网站证书已过期。请检查 Windows 日期和时间。",
        ),
        3 => ("CLIENT_CERTIFICATE_CONTAINS_ERRORS", "客户端证书有误。"),
        4 => ("CERTIFICATE_REVOKED", "网站证书已被吊销。"),
        5 => ("CERTIFICATE_IS_INVALID", "网站证书无效。"),
        6 => (
            "SERVER_UNREACHABLE",
            "无法访问网站服务器。请检查网络或全局网络代理。",
        ),
        7 => ("TIMEOUT", "网页连接超时。请检查网络或全局网络代理。"),
        8 => (
            "ERROR_HTTP_INVALID_SERVER_RESPONSE",
            "服务器返回了无效的响应。",
        ),
        9 => (
            "CONNECTION_ABORTED",
            "网页连接被中断。请检查网络或全局网络代理。",
        ),
        10 => (
            "CONNECTION_RESET",
            "网页连接被重置。请检查网络或全局网络代理。",
        ),
        11 => ("DISCONNECTED", "网络连接已断开。"),
        12 => (
            "CANNOT_CONNECT",
            "无法连接到网站。请检查网络或全局网络代理。",
        ),
        13 => (
            "HOST_NAME_NOT_RESOLVED",
            "无法解析网站域名。请检查 DNS 或全局网络代理。",
        ),
        14 => ("OPERATION_CANCELED", "网页导航已取消。请重试。"),
        15 => ("REDIRECT_FAILED", "网站重定向失败。"),
        16 => ("UNEXPECTED_ERROR", "网页加载时发生意外错误。请重试。"),
        17 => (
            "VALID_AUTHENTICATION_CREDENTIALS_REQUIRED",
            "网站需要有效的身份验证。",
        ),
        18 => (
            "VALID_PROXY_AUTHENTICATION_REQUIRED",
            "代理需要身份验证。请检查全局网络代理。",
        ),
        _ => ("UNRECOGNIZED", "网页加载失败。请检查网络或全局网络代理。"),
    };
    issue(
        "navigation",
        &format!("WebErrorStatus {name} ({status})"),
        cause,
    )
}

pub(super) fn warning(diagnostic: &PortalDiagnostic) {
    eprintln!(
        "[portal] {} ({}): {}",
        diagnostic.stage, diagnostic.code, diagnostic.message
    );
}

pub(super) fn ipc(diagnostic: PortalDiagnostic) -> IpcError {
    IpcError::new(
        "portal_webview",
        format!(
            "{} ({})：{}",
            diagnostic.stage, diagnostic.code, diagnostic.message
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnoses_raw_codes_without_local_paths() {
        let fixture = r"X:\SyntheticDiagnostics\虚构目录\portal_webview";
        let err = windows::core::Error::new(windows::core::HRESULT(0x8007_0005u32 as i32), fixture);
        let denied = hresult("controller_create", err);
        assert_eq!(denied.stage, "controller_create");
        assert_eq!(denied.code, "0x80070005");
        assert!(!format!("{denied:?}").contains("SyntheticDiagnostics"));
        assert_eq!(
            io("profile_create", std::io::Error::from_raw_os_error(3)).code,
            "0x80070003"
        );
        let dns = navigation(13);
        assert_eq!(dns.code, "WebErrorStatus HOST_NAME_NOT_RESOLVED (13)");
        assert!(dns.message.contains("无法解析"));
        assert!(navigation(123).code.contains("(123)"));
    }
}
