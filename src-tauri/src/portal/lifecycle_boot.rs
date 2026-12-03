// 职责：验证与装配原生启动回调。
// 输入：隐藏子窗口、代次和初始化脚本注册结果。
// 输出：仅当前槽位可以完成第一次联网导航。
pub(in crate::portal) use super::state::closed;
use super::*;
use crate::models::PortalDiagnostic;
use crate::portal::webview_win::Context;
pub(in crate::portal) fn current(ctx: &Context) -> bool {
    STORE.with_borrow(|s| {
        s.tabs
            .matches(&ctx.workspace_epoch, &ctx.tab_id, ctx.generation)
    })
}

pub(in crate::portal) fn building(ctx: &Context) -> bool {
    current(ctx) && !guard(&ctx.app)
}

pub(in crate::portal) fn boot_failed(ctx: &Context, error: PortalDiagnostic) {
    host_failed(ctx, error);
    closed(ctx);
}

pub(in crate::portal) fn host_failed(ctx: &Context, error: PortalDiagnostic) {
    if current(ctx) {
        fail(&ctx.app, &ctx.tab_id, error);
    }
}

pub(in crate::portal) fn host_destroyed(ctx: &Context) {
    host_failed(
        ctx,
        diagnostics::issue("host_destroy", "tauri_child", "浏览器子窗口已意外关闭。"),
    );
    closed(ctx);
}

pub(in crate::portal) fn allow_navigation(ctx: &Context, url: &str) -> bool {
    current(ctx)
        && STORE.with_borrow_mut(|s| {
            let Some(slot) = s.slots.get_mut(&ctx.tab_id) else {
                return false;
            };
            if !slot.verified {
                return !std::mem::replace(&mut slot.blank_seen, true) && url == "about:blank";
            }
            super::super::webview_win::navigation_url(&ctx.config, url).is_some()
        })
}

pub(in crate::portal) fn attached(ctx: &Context, native: Native) {
    if !current(ctx) {
        native.shutdown(ctx);
        return;
    }
    let native = Rc::new(native);
    STORE.with_borrow_mut(|s| s.slots.get_mut(&ctx.tab_id).unwrap().native = Some(native.clone()));
    if let Err(error) = native.verify_boot(ctx) {
        browser_failed(ctx, error);
    }
}

pub(in crate::portal) fn boot_verified(ctx: &Context) {
    if !current(ctx) || guard(&ctx.app) {
        return;
    }
    let work = STORE.with_borrow_mut(|state| {
        let slot = state.slots.get_mut(&ctx.tab_id)?;
        if slot.verified {
            return None;
        }
        slot.verified = true;
        let target = state.tabs.tab(&ctx.tab_id)?.url.clone()?;
        Some((slot.native.clone()?, target))
    });
    if let Some((native, target)) = work {
        navigate_to(&ctx.app, &ctx.tab_id, &native, &target);
    }
}

pub(in crate::portal) fn browser_failed(ctx: &Context, diagnostic: PortalDiagnostic) {
    defer(ctx, move |ctx| fail(&ctx.app, &ctx.tab_id, diagnostic));
}

pub(in crate::portal) fn defer(ctx: &Context, work: impl FnOnce(&Context) + Send + 'static) {
    let ctx = ctx.clone();
    tauri::async_runtime::spawn(async move {
        let app = ctx.app.clone();
        let _ = app.run_on_main_thread(move || {
            if current(&ctx) {
                work(&ctx);
            }
        });
    });
}

use std::time::Instant;

pub(crate) fn monitor_needed() -> bool {
    STORE.with_borrow(|state| !state.slots.is_empty() || state.guard.is_some())
}

pub(crate) fn tick(app: &AppHandle) {
    if guard(app) {
        return;
    }
    let expired = STORE.with_borrow(|state| {
        state
            .slots
            .values()
            .filter(|slot| slot.committed.is_none() && Instant::now() >= slot.deadline)
            .map(|slot| slot.ctx.tab_id.clone())
            .collect::<Vec<_>>()
    });
    for id in expired {
        fail(
            app,
            &id,
            diagnostics::issue(
                "controller_create",
                "webview2_boot_timeout",
                "WebView2 启动超过 15 秒。请重试或检查 WebView2 Runtime。",
            ),
        );
    }
}
