// 职责：只向拥有导航与控制器代次的标签派发事件。
// 输入：原生导航、下载交接和故障回调。
// 输出：当前文档认定、元数据更新和按标签释放。
use super::*;
use crate::portal::webview_win::Context;
use crate::{models::PortalDiagnostic, portal::sniffer};
pub(super) fn navigate_to(app: &AppHandle, tab: &str, native: &Native, target: &str) {
    STORE.with_borrow_mut(|state| {
        if let Some(slot) = state.slots.get_mut(tab) {
            slot.requested = Some(target.into());
            slot.pending = None;
            slot.visible = false;
        }
    });
    if let Err(error) = native
        .visibility(false)
        .and_then(|()| native.navigate(target))
    {
        fail(app, tab, error);
    }
}

pub(in crate::portal) fn navigation_starting(
    ctx: &Context,
    id: u64,
    url: &str,
    redirected: bool,
) -> bool {
    if !current(ctx) {
        return false;
    }
    let result = STORE.with_borrow_mut(|state| {
        let slot = state.slots.get_mut(&ctx.tab_id)?;
        let allowed = slot.verified
            && if redirected {
                slot.pending == Some(id)
            } else if let Some(request) = &slot.requested {
                request == url
            } else {
                slot.committed.is_some()
            };
        if !allowed {
            return None;
        }
        slot.pending = Some(id);
        slot.requested = None;
        Some(slot.native.clone())
    });
    let Some(native) = result else { return false };
    if let Some(view) = native {
        view.revoke_input();
    }
    sniffer::invalidate(&ctx.app, &ctx.tab_id, ctx.generation, false);
    true
}

fn base(raw: &str) -> &str {
    raw.split('#').next().unwrap_or_default()
}

pub(in crate::portal) fn commit(
    ctx: &Context,
    id: Option<u64>,
    url: String,
    title: String,
    history: (bool, bool),
) {
    if !current(ctx) {
        return;
    }
    let result = STORE.with_borrow_mut(|s| {
        let slot = s.slots.get_mut(&ctx.tab_id)?;
        if !slot.verified
            || slot.pending != id
            || slot.requested.is_some()
            || (id.is_none() && slot.committed.is_none())
        {
            return None;
        }
        let fresh = id.is_some()
            || slot
                .committed
                .as_deref()
                .is_none_or(|old| base(old) != base(&url));
        slot.pending = None;
        if fresh {
            slot.document_seq = slot
                .document_seq
                .checked_add(1)
                .expect("document sequence exhausted");
        }
        slot.committed = Some(url.clone());
        let native = slot.native.clone();
        let active = s.tabs.active.as_deref() == Some(&ctx.tab_id);
        let tab = s.tabs.tab_mut(&ctx.tab_id)?;
        let status = if active {
            Status::Ready
        } else {
            Status::Sleeping
        };
        let title = title
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect::<String>();
        let modified = tab.url.as_ref() != Some(&url)
            || tab.title != title
            || tab.status != status
            || (tab.can_go_back, tab.can_go_forward) != history;
        tab.url = Some(url);
        tab.title = title;
        tab.status = status;
        (tab.can_go_back, tab.can_go_forward) = history;
        Some((fresh, modified, native))
    });
    if let Some((fresh, modified, native)) = result {
        if fresh {
            if let Some(view) = native {
                view.revoke_input();
            }
            sniffer::native::committed(ctx);
        }
        if id.is_some() {
            let _ = show_active(&ctx.app, &ctx.tab_id);
        }
        if modified {
            changed(&ctx.app);
        }
    }
}

pub(in crate::portal) fn navigation_completed(ctx: &Context, id: u64) {
    if !current(ctx) {
        return;
    }
    let completed = STORE.with_borrow_mut(|s| {
        let slot = s
            .slots
            .get_mut(&ctx.tab_id)
            .filter(|a| a.pending == Some(id))?;
        slot.pending = None;
        let committed = slot.committed.clone()?;
        let native = slot.native.clone()?;
        let active = s.tabs.active.as_deref() == Some(&ctx.tab_id);
        let tab = s.tabs.tab_mut(&ctx.tab_id)?;
        tab.url = Some(committed);
        tab.status = if active {
            Status::Ready
        } else {
            Status::Sleeping
        };
        Some(native)
    });
    if let Some(view) = completed {
        view.revoke_input();
        sniffer::native::committed(ctx);
        let _ = show_active(&ctx.app, &ctx.tab_id);
        changed(&ctx.app);
    }
}

pub(in crate::portal) fn consume_download(ctx: &Context, id: u64) -> bool {
    current(ctx)
        && STORE.with_borrow(|s| {
            s.slots.get(&ctx.tab_id).is_some_and(|slot| {
                slot.pending == Some(id)
                    && slot.native.as_ref().is_some_and(|n| n.consume_download(id))
            })
        })
}

pub(in crate::portal) fn navigation_failed(ctx: &Context, id: u64, diagnostic: PortalDiagnostic) {
    defer(ctx, move |ctx| {
        if STORE.with_borrow(|s| {
            s.slots
                .get(&ctx.tab_id)
                .is_some_and(|slot| slot.pending == Some(id))
        }) {
            fail(&ctx.app, &ctx.tab_id, diagnostic);
        }
    });
}
