// 职责：核验点击当时的桶和目标，并统一限制下载及预览任务。
// 输入：可信主窗的键或受宿主授权的站点候选、目标修订、请求 ID。
// 输出：幂等的已保存素材 ID 或中文失败；不回传候选地址。
use std::{sync::Arc, time::Duration};

use tauri::{AppHandle, Manager};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{job_filing, job_status as status, message, no_target, quick_policy, stale, transport};
use crate::{
    cancel::CancelToken,
    models::{IpcError, PortalDestination, PortalDirectRequest, SnifferDownloadRequest},
    portal::Portal,
};
pub(super) use job_filing::{clean_name, validate_target};

pub(super) fn busy() -> IpcError {
    IpcError::new("sniffer_busy", "下载队列繁忙，请稍后重试。")
}

pub(super) struct Limits {
    slots: Arc<Semaphore>,
    queued: Arc<Semaphore>,
    previews: Arc<Semaphore>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(3)),
            queued: Arc::new(Semaphore::new(32)),
            previews: Arc::new(Semaphore::new(2)),
        }
    }
}

impl Limits {
    pub(super) fn admit(&self) -> Result<OwnedSemaphorePermit, IpcError> {
        self.queued.clone().try_acquire_owned().map_err(|_| busy())
    }
}

enum Selection {
    Detected(PortalDestination),
    Primary,
    #[cfg(windows)]
    Native(message::Observation),
}

pub(crate) async fn download(
    app: AppHandle,
    request: SnifferDownloadRequest,
) -> Result<String, IpcError> {
    let direct = PortalDirectRequest {
        tab_id: request.tab_id,
        epoch: request.epoch,
        key: request.key,
        target_rev: request.target_rev,
        request_id: request.request_id,
    };
    status::wait(admit(
        &app,
        direct,
        Selection::Detected(request.destination),
        None,
    )?)
    .await
}

pub(crate) async fn direct(
    app: AppHandle,
    request: PortalDirectRequest,
) -> Result<String, IpcError> {
    status::wait(admit(&app, request, Selection::Primary, None)?).await
}

#[cfg(windows)]
pub(super) fn quick(
    app: &AppHandle,
    request: PortalDirectRequest,
    item: message::Observation,
    receipt: impl Fn(crate::models::PortalJobStatus) + Send + Sync + 'static,
) -> Result<(), IpcError> {
    admit(
        app,
        request,
        Selection::Native(item),
        Some(Box::new(receipt)),
    )
    .map(|_| ())
}

fn admit(
    app: &AppHandle,
    request: PortalDirectRequest,
    selection: Selection,
    receipt: Option<status::Observer>,
) -> Result<status::Waiter, IpcError> {
    if !message::id(&request.request_id) || !message::id(&request.key) {
        return Err(stale());
    }
    let key = status::Key::from(&request);
    let portal = app.state::<Portal>();
    let cancel = portal.window_cancel();
    let mut state = portal.sniffer.lock().unwrap();
    let bucket = state.bucket(&request.tab_id, &request.epoch)?;
    if cancel.is_cancelled() {
        return Err(stale());
    }
    if let Some((status, waiter)) = state.ledger.replay(&key) {
        drop(state);
        status::emit(app, status, receipt.as_ref());
        return Ok(waiter);
    }
    let target = state.target(&request.tab_id, request.target_rev)?.clone();
    let (item, site_scope) = match selection {
        Selection::Detected(destination) => {
            if destination.root_id != target.root_id || destination.rel_dir != target.rel_dir {
                return Err(no_target());
            }
            (bucket.lookup(&request.key)?.clone(), false)
        }
        Selection::Primary if bucket.primary_key.as_deref() == Some(&request.key) => {
            (bucket.lookup(&request.key)?.clone(), true)
        }
        Selection::Primary => return Err(stale()),
        #[cfg(windows)]
        Selection::Native(item) if item.key == request.key => (item, true),
        #[cfg(windows)]
        Selection::Native(_) => return Err(stale()),
    };
    let page = bucket.page.clone();
    let scope = if site_scope {
        if !quick_policy::check(&page, &item) {
            return Err(transport::not_media());
        }
        match quick_policy::site(&page) {
            Some(quick_policy::QuickSite::MyInstants) => {
                let resolved = portal.config.resolve_proxy();
                transport::verified_proxy(resolved.as_ref().map_err(|_| {
                    IpcError::new(
                        "sniffer_proxy",
                        "MyInstants 网络代理无效，请检查素材网代理设置。",
                    )
                })?)?;
                transport::Scope::MyInstants
            }
            Some(quick_policy::QuickSite::Pinterest) => transport::Scope::Pinterest,
            None => return Err(stale()),
        }
    } else {
        transport::Scope::Public
    };
    let policy = transport::Policy {
        scope,
        expected: Some(item.kind.media_type()),
        mp3_only: matches!(scope, transport::Scope::MyInstants),
    };
    let queue = state.limits.admit()?;
    let limiter = state.limits.slots.clone();
    let (accepted, waiter) = state.ledger.start(key.clone())?;
    drop(state);
    status::emit(app, accepted, receipt.as_ref());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = async {
            let _slot = acquire(limiter, &cancel).await?;
            app.state::<Portal>()
                .sniffer
                .lock()
                .unwrap()
                .bucket(&request.tab_id, &request.epoch)?;
            status::update(&app, &key, None, receipt.as_ref());
            job_filing::run(app.clone(), target, page, item, policy, cancel).await
        }
        .await;
        drop(queue);
        status::update(&app, &key, Some(result), receipt.as_ref());
    });
    Ok(waiter)
}

pub(super) async fn acquire(
    limiter: Arc<Semaphore>,
    cancel: &CancelToken,
) -> Result<OwnedSemaphorePermit, IpcError> {
    let pending = limiter.acquire_owned();
    tokio::pin!(pending);
    let mut clock = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            result = &mut pending => {
                if cancel.is_cancelled() { return Err(stale()); }
                return result.map_err(|_| busy());
            }
            _ = clock.tick() => if cancel.is_cancelled() { return Err(stale()); },
        }
    }
}

pub(crate) async fn preview(
    app: AppHandle,
    tab_id: String,
    epoch: String,
    key: String,
) -> Result<String, IpcError> {
    let portal = app.state::<Portal>();
    let cancel = portal.window_cancel();
    let (page, url, limiter) = {
        let state = portal.sniffer.lock().unwrap();
        let bucket = state.bucket(&tab_id, &epoch)?;
        let url = bucket.lookup(&key)?.preview.clone().ok_or_else(stale)?;
        (bucket.page.clone(), url, state.limits.previews.clone())
    };
    let _slot = limiter.try_acquire_owned().map_err(|_| busy())?;
    let result = transport::preview(
        &url, &job_filing::referer(&page), &cancel, portal.config.phase4_fixture.as_deref(),
    ).await?;
    portal.sniffer.lock().unwrap().bucket(&tab_id, &epoch)?;
    Ok(result)
}
