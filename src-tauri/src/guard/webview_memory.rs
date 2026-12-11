// 职责：配置主窗口 WebView2 低内存启动参数与后台低内存目标切换。
// 输入：MemoryTier 与主窗口聚焦状态变化。
// 输出：Chromium 瘦身启动参数字符串，以及 Windows ICoreWebView2_19 低内存目标切换。
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Manager, WebviewWindow, Window};

use crate::models::MemoryTier;

const BASE_BROWSER_ARGS: &str = "--disable-background-networking --no-first-run \
    --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --disk-cache-size=33554432 --media-cache-size=16777216";

static LOW_MEMORY_ACTIVE: AtomicBool = AtomicBool::new(false);

/// 生成主窗口 WebView2 常规启动参数，按内存档位附加 V8 堆上限。
pub fn main_browser_args(tier: MemoryTier) -> String {
    match super::v8_old_space_mib(tier) {
        Some(mib) => format!("{BASE_BROWSER_ARGS} --js-flags=--max-old-space-size={mib}"),
        None => BASE_BROWSER_ARGS.to_owned(),
    }
}

/// 窗口聚焦变化时切换 WebView2 内存目标：失焦触发低内存回收，回前台恢复常规。
pub fn on_main_focus(window: &Window, focused: bool) {
    if window.label() != "main" {
        return;
    }
    let want_low = !focused;
    if LOW_MEMORY_ACTIVE.swap(want_low, Ordering::AcqRel) == want_low {
        return;
    }
    if let Some(webview) = window.app_handle().get_webview_window("main") {
        apply_memory_target(&webview, want_low);
    }
}

/// 重建或恢复主窗口时同步重置内存目标为常规模式。
pub fn reset_normal(webview: &WebviewWindow) {
    LOW_MEMORY_ACTIVE.store(false, Ordering::Release);
    apply_memory_target(webview, false);
}

#[cfg(windows)]
fn apply_memory_target(webview: &WebviewWindow, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    let _ = webview.with_webview(move |platform| unsafe {
        if let Ok(core) = platform.controller().CoreWebView2() {
            if let Ok(v19) = core.cast::<ICoreWebView2_19>() {
                let _ = v19.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}

#[cfg(not(windows))]
fn apply_memory_target(_webview: &WebviewWindow, _low: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_args_include_v8_limit_for_capped_tiers() {
        let one = main_browser_args(MemoryTier::OneGib);
        assert!(one.contains("--js-flags=--max-old-space-size=192"));
        assert!(one.contains("--disk-cache-size=33554432"));
        assert!(one.contains("--disable-background-networking"));

        let two = main_browser_args(MemoryTier::TwoGib);
        assert!(two.contains("--js-flags=--max-old-space-size=384"));

        let unlimited = main_browser_args(MemoryTier::Unlimited);
        assert!(!unlimited.contains("--js-flags="));
        assert!(unlimited.contains("--media-cache-size=16777216"));
    }
}
