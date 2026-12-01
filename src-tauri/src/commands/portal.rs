// 职责：暴露仅 main 可用的素材网类型化 IPC。
// 输入：可信主视图的站点、视口、导航动作、归档与目录选项。
// 输出：轻量状态和操作结果；原生回调不通过此命令层。
use tauri::{AppHandle, Manager, Webview};

use crate::{
    models::{
        IpcError, PortalArchiveRequest, PortalContentKind, PortalDirectoryMemory, PortalInboxCount,
        PortalMode, PortalNavigation, PortalSite, PortalTargets, PortalViewport,
        PortalWorkspaceView,
    },
    portal::{self, Portal},
    state::AppState,
};

pub(super) fn require_main(view: &Webview) -> Result<(), IpcError> {
    if view.label() == "main" && view.window().label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new(
            "portal_forbidden",
            "仅主窗口允许使用素材网。",
        ))
    }
}

#[tauri::command]
pub fn portal_sites(view: Webview) -> Result<Vec<PortalSite>, IpcError> {
    require_main(&view)?;
    Ok(portal::sites::builtins())
}

#[tauri::command]
pub fn portal_validate_site(view: Webview, site: PortalSite) -> Result<PortalSite, IpcError> {
    require_main(&view)?;
    portal::sites::validate_custom(site)
}

#[tauri::command]
pub async fn portal_state(view: Webview, app: AppHandle) -> Result<PortalWorkspaceView, IpcError> {
    require_main(&view)?;
    portal::view(app).await
}

#[tauri::command]
pub async fn portal_activate(
    view: Webview,
    app: AppHandle,
    site: PortalSite,
    resume_url: Option<String>,
    viewport: PortalViewport,
    retry: Option<bool>,
) -> Result<(), IpcError> {
    require_main(&view)?;
    bounds(viewport)?;
    let site = match portal::sites::builtin_for_open(&site) {
        Some(site) => site,
        None => portal::sites::validate_custom(site)?,
    };
    #[cfg(windows)]
    {
        portal::on_ui(&app, move |app| {
            let result = portal::lifecycle::activate(
                app,
                site,
                resume_url,
                viewport,
                retry.unwrap_or(false),
            );
            portal::monitor(app);
            result
        })
        .await?
    }
    #[cfg(not(windows))]
    {
        let _ = (app, site, resume_url, retry);
        Err(IpcError::new(
            "unsupported_platform",
            "原生素材网仅支持 Windows。",
        ))
    }
}

fn bounds(viewport: PortalViewport) -> Result<(), IpcError> {
    if viewport.valid() {
        Ok(())
    } else {
        Err(IpcError::new("portal_bad_viewport", "无效的素材网视口。"))
    }
}

#[tauri::command]
pub async fn portal_resize(
    view: Webview,
    app: AppHandle,
    viewport: PortalViewport,
) -> Result<(), IpcError> {
    require_main(&view)?;
    bounds(viewport)?;
    #[cfg(windows)]
    portal::on_ui(&app, move |app| portal::lifecycle::resize(app, viewport)).await??;
    #[cfg(not(windows))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub async fn portal_navigate(
    view: Webview,
    app: AppHandle,
    action: PortalNavigation,
) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    portal::on_ui(&app, move |app| portal::lifecycle::navigate(app, action)).await??;
    #[cfg(not(windows))]
    let _ = (app, action);
    Ok(())
}

#[tauri::command]
pub async fn portal_hide(view: Webview, app: AppHandle) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    portal::on_ui(&app, portal::lifecycle::hide).await??;
    #[cfg(not(windows))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub async fn portal_sleep(view: Webview, app: AppHandle) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    portal::on_ui(&app, portal::lifecycle::sleep).await??;
    #[cfg(not(windows))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub async fn portal_forget(view: Webview, app: AppHandle, id: String) -> Result<(), IpcError> {
    require_main(&view)?;
    #[cfg(windows)]
    portal::on_ui(&app, move |app| portal::lifecycle::forget(app, &id)).await??;
    #[cfg(not(windows))]
    let _ = (app, id);
    Ok(())
}

#[tauri::command]
pub fn portal_settings(
    view: Webview,
    app: AppHandle,
    mode: PortalMode,
    targets: PortalTargets,
    include_web_tags: Option<bool>,
    include_certificate: Option<bool>,
) -> Result<(), IpcError> {
    require_main(&view)?;
    app.state::<Portal>().settings(
        mode,
        targets,
        include_web_tags.unwrap_or(true),
        include_certificate.unwrap_or(true),
    );
    Ok(())
}

#[tauri::command]
pub async fn portal_archive(
    view: Webview,
    app: AppHandle,
    request: PortalArchiveRequest,
    remember: Option<bool>,
    include_certificate: Option<bool>,
    use_default: Option<bool>,
) -> Result<(), IpcError> {
    require_main(&view)?;
    portal::archive(
        app,
        request,
        remember.unwrap_or(false),
        include_certificate.unwrap_or(true),
        use_default.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn portal_directory_memory(
    view: Webview,
    app: AppHandle,
    root_id: String,
) -> Result<Vec<PortalDirectoryMemory>, IpcError> {
    require_main(&view)?;
    portal::worker(app, move |app| {
        portal::filing::directory_memory(&app.state::<AppState>(), &root_id)
    })
    .await
}

#[tauri::command]
pub async fn portal_set_default_directory(
    view: Webview,
    app: AppHandle,
    root_id: String,
    rel_dir: String,
) -> Result<(), IpcError> {
    require_main(&view)?;
    portal::worker(app, move |app| {
        portal::filing::set_default_directory(&app.state::<AppState>(), &root_id, &rel_dir)
    })
    .await
}

#[tauri::command]
pub async fn portal_clear_directory_memory(
    view: Webview,
    app: AppHandle,
    root_id: String,
    kind: PortalContentKind,
) -> Result<(), IpcError> {
    require_main(&view)?;
    portal::worker(app, move |app| {
        portal::filing::clear_directory_memory(&app.state::<AppState>(), &root_id, kind)
    })
    .await
}

#[tauri::command]
pub async fn portal_inbox_counts(
    view: Webview,
    app: AppHandle,
) -> Result<Vec<PortalInboxCount>, IpcError> {
    require_main(&view)?;
    portal::worker(app, |app| {
        crate::folders::inbox::list_inbox(&app.state::<AppState>())
    })
    .await
}

#[tauri::command]
pub async fn portal_archive_all(view: Webview, app: AppHandle) -> Result<(), IpcError> {
    require_main(&view)?;
    portal::archive_all(app).await
}

#[tauri::command]
pub async fn portal_discard(view: Webview, app: AppHandle, id: String) -> Result<(), IpcError> {
    require_main(&view)?;
    portal::discard(app, id).await
}

#[tauri::command]
pub fn portal_open_youtube(view: Webview, app: AppHandle) -> Result<(), IpcError> {
    require_main(&view)?;
    if app.state::<Portal>().config.isolated {
        return Err(IpcError::new(
            "portal_isolated",
            "隔离验收不打开外部浏览器。",
        ));
    }
    crate::external::open_youtube_audio_library()
}
