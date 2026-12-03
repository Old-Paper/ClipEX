// 职责：把主窗标签命令排到原生 UI 线程并校验 CSS 视口。
// 输入：当前 workspace_epoch、tab_id、地址或布局序号。
// 输出：标签快照、布局确认，或明确的过期和平台错误。
use tauri::{AppHandle, Webview};

use super::portal::require_main;
use crate::models::{IpcError, PortalLayoutAck, PortalNavigation, PortalTabView, PortalViewport};
#[cfg(windows)]
use crate::portal::{self, lifecycle};

fn bounds(viewport: PortalViewport) -> Result<(), IpcError> {
    viewport
        .valid()
        .then_some(())
        .ok_or_else(|| IpcError::new("portal_bad_viewport", "无效的素材网视口。"))
}

#[cfg(not(windows))]
fn unsupported<T>() -> Result<T, IpcError> {
    Err(IpcError::new(
        "unsupported_platform",
        "原生素材网仅支持 Windows。",
    ))
}

#[tauri::command]
pub async fn portal_tab_new(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
) -> Result<PortalTabView, IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| lifecycle::new_tab(app, &workspace_epoch)).await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_activate(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
    viewport: PortalViewport,
    retry: bool,
) -> Result<(), IpcError> {
    require_main(&view)?;
    bounds(viewport)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::activate(app, &workspace_epoch, &tab_id, viewport, retry)?;
        portal::monitor(app);
        Ok(())
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch, tab_id, retry);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_tab_go(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
    url: String,
    site_id: Option<String>,
    viewport: PortalViewport,
) -> Result<(), IpcError> {
    require_main(&view)?;
    bounds(viewport)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::go(app, &workspace_epoch, &tab_id, url, site_id, viewport)?;
        portal::monitor(app);
        Ok(())
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch, tab_id, url, site_id);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_resize(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
    layout_seq: u32,
    viewport: PortalViewport,
    occluded: bool,
) -> Result<PortalLayoutAck, IpcError> {
    require_main(&view)?;
    bounds(viewport)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::resize(
            app,
            &workspace_epoch,
            &tab_id,
            layout_seq,
            viewport,
            occluded,
        )
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch, tab_id, layout_seq, occluded);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_navigate(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
    action: PortalNavigation,
) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::navigate(app, &workspace_epoch, &tab_id, action)
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch, tab_id, action);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_forget(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
    tab_id: String,
) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::forget(app, &workspace_epoch, &tab_id)
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch, tab_id);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_tab_suspend_background(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
) -> Result<u32, IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| {
        lifecycle::suspend_background(app, &workspace_epoch)
    })
    .await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch);
        unsupported()
    }
}

#[tauri::command]
pub async fn portal_sleep(
    view: Webview,
    app: AppHandle,
    workspace_epoch: String,
) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    return portal::on_ui(&app, move |app| lifecycle::leave(app, &workspace_epoch)).await?;
    #[cfg(not(windows))]
    {
        let _ = (app, workspace_epoch);
        unsupported()
    }
}
