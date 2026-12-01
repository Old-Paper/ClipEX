// 职责：关联本地标签与原生 WebView2 的主线程回调。
// 输入：浏览器启动、导航和故障事件及其代数。
// 输出：过滤过期事件，提交轻量状态并控制原生视图。
use super::webview_win::Context;
use super::*;
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::GetClientRect,
};

fn make_bounds(
    parent: HWND,
    scale: f64,
    viewport: PortalViewport,
) -> Result<RECT, PortalDiagnostic> {
    let mut client = RECT::default();
    unsafe { GetClientRect(parent, &mut client) }
        .map_err(|error| diagnostics::hresult("get_client_rect", error))?;
    Ok(physical_bounds(client, scale, viewport))
}

fn physical_bounds(client: RECT, scale: f64, viewport: PortalViewport) -> RECT {
    let x = |css: f64| ((css * scale).round() as i32).clamp(0, client.right.max(0));
    let y = |css: f64| ((css * scale).round() as i32).clamp(0, client.bottom.max(0));
    RECT {
        left: x(viewport.x),
        top: y(viewport.y),
        right: x(viewport.x + viewport.width),
        bottom: y(viewport.y + viewport.height),
    }
}

pub(super) fn window_geometry(app: &AppHandle) -> Result<(HWND, f64), PortalDiagnostic> {
    let window_error = || {
        diagnostics::issue(
            "main_window",
            "window_unavailable",
            "素材网宿主窗口不可用，请重试。",
        )
    };
    let main = app.get_webview_window("main").ok_or_else(window_error)?;
    let parent = main.hwnd().map_err(|_| window_error())?;
    let scale = main.scale_factor().map_err(|_| window_error())?;
    Ok((HWND(parent.0), scale))
}

pub(super) fn layout(
    app: &AppHandle,
    view: &Native,
    viewport: PortalViewport,
    hidden: bool,
) -> Result<bool, PortalDiagnostic> {
    let (parent, scale) = window_geometry(app)?;
    let bounds = make_bounds(parent, scale, viewport)?;
    view.layout(bounds)?;
    let show = !hidden && bounds.right > bounds.left && bounds.bottom > bounds.top;
    view.visibility(show)?;
    Ok(show)
}

pub(in crate::portal) fn still_starting(generation: u64) -> bool {
    SLOT.with_borrow(|slot| slot.boot.accepts(generation))
}

pub(in crate::portal) fn ready(ctx: &Context, native: Result<Native, PortalDiagnostic>) {
    let selected = SLOT.with_borrow_mut(|slot| {
        slot.boot
            .finish(ctx.generation)
            .then(|| slot.selected.clone())
            .flatten()
    });
    let Some(selected) = selected else { return }; // A late successful Native closes in Drop.
    let native = match native {
        Ok(native) => Rc::new(native),
        Err(error) => {
            fail(&ctx.app, error);
            return;
        }
    };
    if guard(&ctx.app) {
        native.shutdown(&ctx.app);
        return;
    }
    SLOT.with_borrow_mut(|slot| slot.native = Some(native.clone()));
    if let Err(error) = layout(&ctx.app, &native, selected.viewport, true)
        .and_then(|_| native.navigate(&selected.target))
    {
        fail(&ctx.app, error);
    }
}

pub(in crate::portal) fn navigation_starting(ctx: &Context, id: u64, url: &str) -> bool {
    let accepted = SLOT.with_borrow_mut(|slot| {
        if slot.boot.generation != ctx.generation || slot.native.is_none() {
            return false;
        }
        let Some(active) = slot.selected.as_mut() else {
            return false;
        };
        // The starting ID owns a redirect chain. Don't attach a late redirect to a new tab.
        if slot.committed_site.is_none() && slot.navigation != Some(id) && active.target != url {
            return false;
        }
        slot.navigation = Some(id);
        active.target = url.into();
        true
    });
    if accepted {
        crate::portal::sniffer::invalidate(&ctx.app, false);
    }
    accepted
}

fn may_commit(slot: &Slot, generation: u64, navigation: Option<u64>) -> bool {
    generation == slot.boot.generation
        && slot.selected.is_some()
        && match navigation {
            Some(id) => slot.navigation == Some(id),
            None => slot.committed_site.is_some() && slot.navigation.is_none(),
        }
}

pub(in crate::portal) fn navigation_completed(ctx: &Context, id: u64) {
    SLOT.with_borrow_mut(|slot| {
        if may_commit(slot, ctx.generation, Some(id)) {
            slot.navigation = None;
            if let Some(selected) = slot.selected.as_mut() {
                if let Some(tab) = slot.tabs.get(&selected.site.id) {
                    selected.target = tab.url.clone();
                }
            }
        }
    });
}

pub(in crate::portal) fn navigation_failed(ctx: &Context, id: u64, diagnostic: PortalDiagnostic) {
    let (generation, app) = (ctx.generation, ctx.app.clone());
    let main = app.clone();
    // Let the event handler return before closing its controller. Check the ID again afterwards.
    let result = ctx.app.run_on_main_thread(move || {
        if SLOT.with_borrow(|slot| may_commit(slot, generation, Some(id))) {
            fail(&main, diagnostic);
        }
    });
    if result.is_err() {
        diagnostics::warning(&diagnostics::issue(
            "main_thread",
            "dispatch_failed",
            "无法在主线程提交网页诊断。",
        ));
    }
}

pub(in crate::portal) fn commit(
    ctx: &Context,
    navigation: Option<u64>,
    url: String,
    title: String,
) {
    let result = SLOT.with_borrow_mut(|slot| {
        if !may_commit(slot, ctx.generation, navigation) {
            return None;
        }
        if navigation.is_some() {
            slot.navigation = None;
        }
        let active = slot.selected.as_mut()?;
        let title: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect();
        let tab = slot
            .tabs
            .entry(active.site.id.clone())
            .or_insert_with(|| PortalTabView {
                id: active.site.id.clone(),
                url: String::new(),
                title: String::new(),
            });
        let reveal = slot.committed_site.as_ref() != Some(&tab.id) && slot.hidden.is_none();
        let modified = tab.url != url || tab.title != title;
        active.target = url.clone();
        if modified {
            tab.url = url;
            tab.title = title;
        }
        slot.committed_site = Some(tab.id.clone());
        Some((
            reveal.then(|| (slot.native.clone(), active.viewport)),
            modified,
        ))
    });
    if let Some((layout_update, modified)) = result {
        if let Some((Some(native), viewport)) = layout_update {
            if let Err(error) = show(&ctx.app, &native, viewport) {
                fail(&ctx.app, error);
                return;
            }
        }
        if modified {
            changed(&ctx.app);
        }
    }
}

pub(in crate::portal) fn follow_popup(ctx: &Context, url: String) {
    let generation = ctx.generation;
    let Some(revision) = SLOT.with_borrow(|slot| {
        (slot.boot.generation == generation && slot.committed_site.is_some())
            .then_some(slot.revision)
    }) else {
        return;
    };
    let main = ctx.app.clone();
    let _ = ctx.app.run_on_main_thread(move || {
        let native = SLOT.with_borrow(|slot| {
            (slot.boot.generation == generation
                && slot.revision == revision
                && slot.hidden.is_none())
            .then(|| slot.native.clone())
            .flatten()
        });
        if let Some(native) = native {
            if let Err(error) = native.navigate(&url) {
                fail(&main, error);
            }
        }
    });
}

pub(in crate::portal) fn browser_failed(ctx: &Context, diagnostic: PortalDiagnostic) {
    let (generation, app) = (ctx.generation, ctx.app.clone());
    let _ = ctx.app.run_on_main_thread(move || {
        if SLOT.with_borrow(|slot| slot.boot.generation == generation) {
            fail(&app, diagnostic);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_css_to_physical_pixels_once_and_clips_to_client() {
        let client = RECT {
            left: 0,
            top: 0,
            right: 600,
            bottom: 450,
        };
        let css = PortalViewport {
            x: 24.0,
            y: 30.0,
            width: 400.0,
            height: 305.0,
        };
        let bounds = physical_bounds(client, 1.5, css);
        assert_eq!(
            (bounds.left, bounds.top, bounds.right, bounds.bottom),
            (36, 45, 600, 450)
        );
    }

    #[test]
    fn stale_navigation_does_not_commit_to_reselected_tab() {
        let mut slot = Slot {
            selected: Some(Selection {
                site: PortalSite::default(),
                viewport: PortalViewport {
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                },
                target: "https://pixabay.com/".into(),
            }),
            navigation: Some(42),
            ..Default::default()
        };
        let generation = slot.boot.begin(Instant::now()).unwrap();
        assert!(!may_commit(&slot, generation - 1, Some(42)));
        assert!(!may_commit(&slot, generation, Some(41)));
        assert!(!may_commit(&slot, generation, None));
        assert!(may_commit(&slot, generation, Some(42)));
        slot.navigation = None;
        slot.committed_site = Some("pixabay".into());
        assert!(may_commit(&slot, generation, None));
        assert!(!may_commit(&slot, generation, Some(42)));
    }
}
