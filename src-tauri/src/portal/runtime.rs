// 职责：把 WebView2 操作串行调度到 UI 线程，把归档移到工作线程。
// 输入：主窗口 IPC、下载完成回调与资源守护状态。
// 输出：不含本地路径的队列与入库事件。
#[cfg(windows)]
use std::sync::atomic::Ordering;

#[cfg(windows)]
use super::filing::Ingest;

use tauri::{AppHandle, Manager};

use crate::{
    models::{
        IpcError, PortalArchiveRequest, PortalChange, PortalMode, PortalTargets,
        PortalWorkspaceView,
    },
    state::AppState,
};

use super::{filing::ArchiveOptions, notify, transfer::FinishedDownload, Portal};

pub(crate) async fn on_ui<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle) -> T + Send + 'static,
) -> Result<T, IpcError> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let main = app.clone();
    app.run_on_main_thread(move || {
        let _ = send.send(work(&main));
    })
    .map_err(|_| ui_closed())?;
    receive.await.map_err(|_| ui_closed())
}

fn ui_closed() -> IpcError {
    IpcError::new("portal_window_closed", "素材网窗口已关闭。")
}

#[cfg(windows)]
pub(crate) fn monitor(app: &AppHandle) {
    if app
        .state::<Portal>()
        .monitoring
        .swap(true, Ordering::AcqRel)
    {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let active = on_ui(&app, |app| {
                super::lifecycle::tick(app);
                let active = super::lifecycle::monitor_needed();
                if !active {
                    app.state::<Portal>()
                        .monitoring
                        .store(false, Ordering::Release);
                }
                active
            })
            .await;
            if !matches!(active, Ok(true)) {
                break;
            }
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn monitor(_app: &AppHandle) {}

pub(crate) async fn view(app: AppHandle) -> Result<PortalWorkspaceView, IpcError> {
    #[cfg(windows)]
    let mut snapshot = on_ui(&app, super::lifecycle::snapshot).await?;
    #[cfg(not(windows))]
    let mut snapshot = PortalWorkspaceView {
        sleeping: true,
        ..Default::default()
    };
    worker(app, move |app| {
        let portal = app.state::<Portal>();
        snapshot.queue = portal.filing.lock().unwrap().views();
        snapshot.mode = portal.preferences.lock().unwrap().mode;
        Ok(snapshot)
    })
    .await
}

fn active_root(state: &AppState, targets: &PortalTargets) -> Result<String, IpcError> {
    if let Some(target) = &targets.fallback {
        return Ok(target.root_id.clone());
    }
    let mut online = state
        .db
        .mounted_roots()?
        .into_iter()
        .filter(|root| crate::folders::paths::PinnedDir::root(root, &state.data_dir).is_ok());
    let no_target = || IpcError::new("portal_no_target", "请选择当前素材库后再归档。");
    let only = online.next().ok_or_else(no_target)?;
    if online.next().is_some() {
        return Err(no_target());
    }
    Ok(only.root_id)
}

fn filed(
    app: &AppHandle,
    root_id: String,
    asset_id: String,
    notice: Option<String>,
    _cancel: &crate::cancel::CancelToken,
) {
    #[cfg(windows)]
    super::filing_enrichment::schedule(app, &asset_id, _cancel);
    notify(
        app,
        PortalChange {
            root_id: Some(root_id),
            asset_id: Some(asset_id),
            notice,
        },
    );
}

#[cfg(windows)]
pub(crate) fn finished(app: &AppHandle, download: FinishedDownload) {
    let cancel = app.state::<Portal>().window_cancel();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let portal = app.state::<Portal>();
        let state = app.state::<AppState>();
        let path = download.path.clone();
        let mut filing = portal.filing.lock().unwrap();
        if cancel.is_cancelled() || !portal.stage.lock().unwrap().release(&path) {
            return;
        }
        let automatic = download.metadata.automatic_certificate_asset_id.is_some();
        if automatic && !portal.automatic_certificate_enabled() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let ingest = filing.ingest(&state, download);
        let change = match ingest {
            Ok(Ingest::Queued(id)) => {
                let prefs = portal.preferences();
                let mut change = PortalChange::default();
                if matches!(prefs.mode, PortalMode::Silent) {
                    let _foreground = super::filing_enrichment::foreground(&portal.enrichment);
                    let filed = active_root(&state, &prefs.targets).and_then(|root| {
                        let (asset, notice) = filing.archive_default_options(
                            &state,
                            &id,
                            &root,
                            (prefs.include_web_tags, prefs.include_certificate),
                            true,
                            &cancel,
                        )?;
                        Ok((root, asset, notice))
                    });
                    match filed {
                        Ok((root, asset, notice)) => {
                            super::filing_enrichment::schedule(&app, &asset, &cancel);
                            change.root_id = Some(root);
                            change.asset_id = Some(asset);
                            change.notice = notice;
                        }
                        Err(err) => change.notice = Some(err.message),
                    }
                }
                change
            }
            Ok(Ingest::CertificateBound { root_id, asset_id }) => PortalChange {
                root_id,
                asset_id: Some(asset_id),
                notice: Some(
                    if automatic {
                        super::filing::AUTO_CERTIFICATE_BOUND
                    } else {
                        "已绑定 Pixabay 授权证书"
                    }
                    .into(),
                ),
            },
            Ok(Ingest::CertificateStored) => PortalChange::default(),
            Err(err) => {
                let _ = std::fs::remove_file(&path);
                PortalChange {
                    notice: (!automatic).then_some(err.message),
                    ..PortalChange::default()
                }
            }
        };
        let tag_certificate = filing.tag_certificate.take();
        drop(filing);
        notify(&app, change);
        if let Some(hint) = tag_certificate {
            super::webview_win::webview_pixabay::tag_tasks::certificate(&app, hint);
        }
    });
}

pub(crate) async fn archive(
    app: AppHandle,
    request: PortalArchiveRequest,
    remember: bool,
    include_certificate: bool,
    use_default: bool,
) -> Result<(), IpcError> {
    let cancel = app.state::<Portal>().window_cancel();
    worker(app, move |app| {
        let portal = app.state::<Portal>();
        let state = app.state::<AppState>();
        #[cfg(windows)]
        let _foreground = super::filing_enrichment::foreground(&portal.enrichment);
        let root = request.destination.root_id.clone();
        let (asset, notice) = portal.filing.lock().unwrap().archive_options(
            &state,
            request,
            ArchiveOptions {
                remember: remember && !use_default,
                include_certificate,
                use_default,
            },
            &cancel,
        )?;
        filed(app, root, asset, notice, &cancel);
        Ok(())
    })
    .await
}

pub(crate) async fn archive_all(app: AppHandle) -> Result<(), IpcError> {
    let cancel = app.state::<Portal>().window_cancel();
    worker(app, move |app| {
        let portal = app.state::<Portal>();
        let state = app.state::<AppState>();
        let prefs = portal.preferences();
        let mut failure = None;
        let mut filing = portal.filing.lock().unwrap();
        let items = filing.views();
        if items.is_empty() {
            return Ok(());
        }
        #[cfg(windows)]
        let _foreground = super::filing_enrichment::foreground(&portal.enrichment);
        let root = active_root(&state, &prefs.targets)?;
        for item in items {
            match filing.archive_default_options(
                &state,
                &item.id,
                &root,
                (prefs.include_web_tags, prefs.include_certificate),
                false,
                &cancel,
            ) {
                Ok((asset, notice)) => filed(app, root.clone(), asset, notice, &cancel),
                Err(err) => {
                    failure.get_or_insert(err);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    })
    .await
}

pub(crate) async fn discard(app: AppHandle, id: String) -> Result<(), IpcError> {
    worker(app, move |app| {
        app.state::<Portal>().filing.lock().unwrap().discard(&id)?;
        notify(app, PortalChange::default());
        Ok(())
    })
    .await
}

pub(crate) async fn worker<T: Send + 'static>(
    app: AppHandle,
    job: impl FnOnce(&AppHandle) -> Result<T, IpcError> + Send + 'static,
) -> Result<T, IpcError> {
    tauri::async_runtime::spawn_blocking(move || job(&app))
        .await
        .map_err(|_| IpcError::new("portal_worker", "素材网归档任务异常退出。"))?
}
