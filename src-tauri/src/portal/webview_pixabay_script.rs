// 职责：运行定向的只读证书探测脚本或单次点击。
// 输入：当前 WebView2、原生校验参数和完成回调。
// 输出：JS 提交结果；脚本无需任何跨进程桥接。
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2ExecuteScriptCompletedHandler,
};
use windows::core::PCWSTR;

const CONTROL: &str = include_str!("webview_pixabay.js");
const TAGS: &str = include_str!("webview_pixabay_tags.js");
const DETAIL: &str = include_str!("webview_pixabay_detail.js");

pub(super) fn script(
    view: &ICoreWebView2,
    args: serde_json::Value,
    callback: &ICoreWebView2ExecuteScriptCompletedHandler,
) -> bool {
    let source = match args["mode"].as_str() {
        Some("detail_tags") => format!("({DETAIL})({args}, ({TAGS}))"),
        _ => format!("({CONTROL})({args}, ({TAGS}))"),
    };
    let script: Vec<u16> = source.encode_utf16().chain([0]).collect();
    unsafe {
        view.ExecuteScript(PCWSTR(script.as_ptr()), callback)
            .is_ok()
    }
}
