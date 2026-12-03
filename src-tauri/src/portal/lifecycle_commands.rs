// 职责：校验和执行活动标签的显式导航。
// 输入：授权的网页地址、站点提示或历史操作。
// 输出：同一标签上的导航请求和重建意图。
use super::*;
use crate::portal::{sites, url_policy, webview_win};
pub(crate) fn go(
    app: &AppHandle,
    epoch: &str,
    tab: &str,
    url: String,
    site_id: Option<String>,
    viewport: PortalViewport,
) -> Result<(), IpcError> {
    active(epoch, tab)?;
    viewport_layout::validate(viewport)?;
    let config = &app.state::<Portal>().config;
    let hinted = site_id
        .as_deref()
        .map(|id| {
            let candidate = crate::models::PortalSite {
                id: id.into(),
                name: "素材站点".into(),
                url: url.clone(),
            };
            sites::builtin_for_open(&candidate)
                .map(Ok)
                .unwrap_or_else(|| sites::validate_custom(candidate))
        })
        .transpose()?;
    let allowed = url_policy::public_https(&url).is_some()
        || config
            .mock
            .as_ref()
            .is_some_and(|mock| url::Url::parse(&url).is_ok_and(|u| u.origin() == mock.origin()));
    let raw = if hinted.is_some() {
        config.mock.as_ref().map_or(url.as_str(), url::Url::as_str)
    } else {
        url.as_str()
    };
    let target = allowed
        .then(|| webview_win::navigation_url(config, raw))
        .flatten()
        .ok_or_else(|| {
            IpcError::new("portal_invalid_url", "请输入可访问的公开 HTTPS 网页地址。")
        })?;
    open(
        app,
        tab,
        target.into(),
        hinted.map(|site| site.id),
        viewport,
    )
}

pub(super) fn open(
    app: &AppHandle,
    tab: &str,
    target: String,
    site_id: Option<String>,
    viewport: PortalViewport,
) -> Result<(), IpcError> {
    let live = STORE.with_borrow_mut(|state| {
        state.viewport = viewport;
        let view = state.tabs.tab_mut(tab).expect("validated tab");
        view.kind = PortalTabKind::Web;
        view.site_id = site_id;
        view.url = Some(target.clone());
        view.status = Status::Booting;
        view.suspended = false;
        state
            .slots
            .get(tab)
            .and_then(|slot| slot.native.clone().filter(|_| slot.verified))
    });
    if !guard(app) {
        if let Some(view) = live {
            navigate_to(app, tab, &view, &target);
        } else {
            ensure(app);
        }
    }
    changed(app);
    Ok(())
}

pub(crate) fn navigate(
    app: &AppHandle,
    epoch: &str,
    tab: &str,
    action: PortalNavigation,
) -> Result<(), IpcError> {
    active(epoch, tab)?;
    if guard(app) {
        return Ok(());
    }
    let view = STORE
        .with_borrow(|state| {
            state
                .slots
                .get(tab)
                .filter(|slot| slot.verified)
                .and_then(|slot| slot.native.clone())
        })
        .ok_or_else(|| IpcError::new("portal_webview", "请先唤醒素材网浏览器。"))?;
    view.action(action).map_err(diagnostics::ipc)
}
