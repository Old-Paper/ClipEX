// 职责：绑定原生文档和活动视口到消息及下载。
// 输入：原生发送控制器代次、提交文档和可见性。
// 输出：经验证的消息接收端、下载归属与弹窗。
use super::*;
use crate::models::{PortalChange, PortalSite, PortalWorkspaceView};
use crate::portal::webview_win::Context;
pub(in crate::portal) fn follow_popup(ctx: &Context, url: String) {
    let Some(parent) = sniffer_document(ctx) else {
        return;
    };
    if !STORE.with_borrow_mut(|state| state.tabs.popup()) {
        return;
    }
    defer(ctx, move |ctx| {
        if !current(ctx) {
            return;
        }
        let viewport = HIDDEN_VIEWPORT;
        match new_tab(&ctx.app, &ctx.workspace_epoch) {
            Ok(tab) => {
                STORE.with_borrow_mut(|state| {
                    state.openers.insert(tab.tab_id.clone(), parent);
                });
                let _ = open(&ctx.app, &tab.tab_id, url, None, viewport);
            }
            Err(error) => crate::portal::notify(
                &ctx.app,
                PortalChange {
                    notice: Some(error.message),
                    ..Default::default()
                },
            ),
        }
    });
}

pub(in crate::portal) fn sniffer_document(ctx: &Context) -> Option<String> {
    if !current(ctx) {
        return None;
    }
    STORE.with_borrow(|s| {
        let slot = s.slots.get(&ctx.tab_id)?;
        (slot.verified && slot.pending.is_none() && slot.requested.is_none())
            .then(|| slot.committed.clone())
            .flatten()
    })
}

pub(in crate::portal) fn sniffer_active(ctx: &Context) -> bool {
    sniffer_document(ctx).is_some()
        && STORE.with_borrow(|s| {
            s.tabs.active.as_deref() == Some(&ctx.tab_id)
                && s.slots.get(&ctx.tab_id).is_some_and(|slot| slot.visible)
        })
}

pub(in crate::portal) fn sniffer_post(
    _: &AppHandle,
    tab: &str,
    generation: u64,
    value: &serde_json::Value,
) {
    let native = STORE.with_borrow(|s| {
        let slot = s.slots.get(tab)?;
        (slot.ctx.generation == generation && slot.pending.is_none())
            .then(|| slot.native.clone())
            .flatten()
    });
    if let Some(view) = native {
        view.post(value);
    }
}

pub(in crate::portal) fn document_seq(generation: u64) -> Option<u64> {
    STORE.with_borrow(|s| {
        s.slots
            .values()
            .find(|slot| {
                slot.ctx.generation == generation
                    && (slot.committed.is_some() || slot.opener.is_some())
            })
            .map(|slot| slot.document_seq.max(1))
    })
}

pub(in crate::portal) fn download_source(generation: u64) -> Option<(PortalSite, String)> {
    STORE.with_borrow(|s| {
        if s.guard.is_some() {
            return None;
        }
        let (id, slot) = s
            .slots
            .iter()
            .find(|(_, slot)| slot.ctx.generation == generation && slot.verified)?;
        let source = slot.committed.as_ref().or(slot.opener.as_ref())?;
        let tab = s.tabs.tab(id)?;
        let actual = url::Url::parse(source).ok()?;
        let site = if slot.ctx.config.mock.is_some() {
            tab.site_id
                .as_deref()
                .and_then(crate::portal::sites::normalize_builtin)
        } else {
            crate::portal::sites::builtins().into_iter().find(|site| {
                url::Url::parse(&site.url)
                    .is_ok_and(|home| crate::portal::sites::same_site(&actual, &home))
            })
        }
        .unwrap_or_else(|| PortalSite {
            id: "external".into(),
            name: actual.host_str().unwrap_or_default().into(),
            url: source.clone(),
        });
        Some((site, source.clone()))
    })
}

pub(crate) fn snapshot(_: &AppHandle) -> PortalWorkspaceView {
    STORE.with_borrow(|state| {
        let current = state
            .tabs
            .active
            .as_deref()
            .and_then(|id| state.tabs.tab(id));
        let status = if state.guard.is_some() {
            Status::GuardPaused
        } else {
            current.map_or(Status::Sleeping, |tab| tab.status)
        };
        PortalWorkspaceView {
            status,
            sleeping: matches!(status, Status::Sleeping | Status::GuardPaused),
            tabs: state.tabs.tabs.clone(),
            active_tab_id: state.tabs.active.clone(),
            workspace_epoch: state.tabs.epoch.clone(),
            revision: state.tabs.revision,
            diagnostic: current
                .and_then(|tab| state.errors.get(&tab.tab_id))
                .cloned(),
            guard_process: state.guard.clone(),
            ..Default::default()
        }
    })
}
