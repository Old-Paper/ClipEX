// 职责：把归档与文件通知接入串行单路径索引和挂载根对账。
// 输入：授权挂载根、原生通知、归档路径和后台执行结果。
// 输出：调度可取消的已去重任务，只发布已提交的媒体变化。
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::{cancel::CancelToken, state::AppState};

use super::{live_events, live_index, live_watch::LiveWatch, paths};
use pending::{Next, Pending};

#[path = "live_queue_pending.rs"]
mod pending;

#[cfg(test)]
#[path = "live_queue_tests.rs"]
mod tests;

#[derive(Default)]
struct Queue {
    pending: Mutex<Pending>,
    wake: Notify,
    cancel: CancelToken,
}

pub(crate) struct LiveMedia {
    queue: Arc<Queue>,
    watch: LiveWatch,
    callback_handle: Arc<Mutex<Option<AppHandle>>>,
    pub(super) updates: live_events::Updates,
}

impl LiveMedia {
    pub(crate) fn init(app: &AppHandle) {
        let queue = Arc::new(Queue::default());
        let callback_handle = Arc::new(Mutex::new(Some(app.clone())));
        let watch = LiveWatch::new({
            let handle = callback_handle.clone();
            let queue = queue.clone();
            move |notice| {
                let app = handle.lock().unwrap().clone();
                if let Some(app) = app {
                    schedule(&app, &queue, |pending, now| pending.notice(notice, now));
                }
            }
        });
        app.manage(Self {
            queue,
            watch,
            callback_handle,
            updates: Default::default(),
        });
        app.state::<AppState>().enrichment.start(app);
        refresh_watches(app);
    }

    pub(crate) fn stop(&self) {
        self.callback_handle.lock().unwrap().take();
        self.queue.cancel.cancel();
        self.queue.pending.lock().unwrap().stop();
        self.queue.wake.notify_one();
        self.watch.shutdown();
    }
}

pub(crate) fn refresh_watches(app: &AppHandle) {
    let Some(service) = app.try_state::<LiveMedia>() else {
        return;
    };
    let s = app.state::<AppState>();
    // Serialize against attach/detach so an older snapshot cannot reinstall a removed watch.
    let _slot = s.import_slot.lock().unwrap();
    let Ok(roots) = s.db.mounted_roots() else {
        return;
    };
    let roots: HashMap<_, _> = roots
        .into_iter()
        .filter_map(|root| {
            let path = paths::current_root(&root.display_path, &root.path_key).ok()?;
            paths::reject_private_overlap(&path, &s.data_dir).ok()?;
            Some((root.path_key, path))
        })
        .collect();
    let watch_paths: Vec<_> = roots.values().cloned().collect();
    service.queue.pending.lock().unwrap().set_roots(roots);
    service.queue.wake.notify_one();
    service.watch.set_roots(watch_paths);
}

pub(crate) fn filed(app: &AppHandle, path: PathBuf) {
    let (Some(service), Ok(key)) = (app.try_state::<LiveMedia>(), paths::path_key(&path)) else {
        return;
    };
    let root = service.queue.pending.lock().unwrap().root_for(&key);
    let root = if let Some(root) = root {
        (root, None)
    } else {
        // A newly attached root may already admit filing before its watch is installed.
        // This fallback is on the application filing thread, never a native watcher.
        let s = app.state::<AppState>();
        let _slot = s.import_slot.lock().unwrap();
        let Ok(roots) = s.db.mounted_roots() else {
            return;
        };
        let Some(root) = roots.into_iter().find(|root| below(&root.path_key, &key)) else {
            return;
        };
        let Ok(root_path) = paths::current_root(&root.display_path, &root.path_key) else {
            return;
        };
        if paths::reject_private_overlap(&root_path, &s.data_dir).is_err() {
            return;
        }
        schedule(app, &service.queue, |pending, now| {
            pending.filed(key, path, (root.path_key, Some(root_path)), now)
        });
        return;
    };
    schedule(app, &service.queue, |pending, now| {
        pending.filed(key, path, root, now)
    });
}

fn below(root: &str, path: &str) -> bool {
    path.strip_prefix(root).is_some_and(|suffix| {
        !suffix.is_empty() && (root.ends_with('/') || suffix.starts_with('/'))
    })
}

fn schedule(app: &AppHandle, queue: &Arc<Queue>, f: impl FnOnce(&mut Pending, Instant) -> bool) {
    let mut pending = queue.pending.lock().unwrap();
    if pending.stopped || !f(&mut pending, Instant::now()) {
        return;
    }
    if !pending.running {
        pending.running = true;
        tauri::async_runtime::spawn(run(app.clone(), queue.clone()));
    }
    queue.wake.notify_one();
}

async fn run(app: AppHandle, queue: Arc<Queue>) {
    loop {
        let next = queue.pending.lock().unwrap().next(Instant::now());
        match next {
            Next::Stop => return,
            Next::Sleep(until) => {
                tokio::select! {
                    _ = tokio::time::sleep_until(until.into()) => {},
                    _ = queue.wake.notified() => {},
                }
            }
            Next::Path(key, job) => {
                let worker = app.clone();
                let path = job.path.clone();
                let old = job.renamed_from.clone();
                let modified_only = job.modified_only;
                let result = tauri::async_runtime::spawn_blocking(move || {
                    live_index::apply_notice(
                        &worker.state::<AppState>(),
                        &path,
                        old.as_deref(),
                        modified_only,
                    )
                })
                .await;
                if queue.cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok(Ok(live_index::Change::Metadata(update))) => {
                        let id = update.asset_id.clone();
                        if update.inserted {
                            live_events::publish_root(&app, update.root_id.clone());
                        }
                        live_events::publish(&app, *update);
                        app.state::<AppState>().enrichment.enqueue(id);
                    }
                    Ok(Ok(live_index::Change::Root(id))) => live_events::publish_root(&app, id),
                    Ok(Ok(live_index::Change::None)) => {}
                    Ok(Ok(live_index::Change::Rescan)) => {
                        queue
                            .pending
                            .lock()
                            .unwrap()
                            .path_result(key, job, None, Instant::now());
                    }
                    retry => {
                        let reason = retry
                            .ok()
                            .and_then(Result::err)
                            .unwrap_or(live_index::Retry::File);
                        queue.pending.lock().unwrap().path_result(
                            key,
                            job,
                            Some(reason),
                            Instant::now(),
                        );
                    }
                }
            }
            Next::Root(key, root) => {
                let worker = app.clone();
                let cancel = queue.cancel.clone();
                let result = tauri::async_runtime::spawn_blocking(move || {
                    live_index::reconcile_root(&worker.state::<AppState>(), &root, &cancel)
                })
                .await;
                if queue.cancel.is_cancelled() {
                    return;
                }
                queue.pending.lock().unwrap().root_result(
                    &key,
                    !matches!(result, Ok(Ok(_))),
                    Instant::now(),
                );
                if let Ok(Ok(Some(id))) = result {
                    live_events::publish_root(&app, id);
                }
            }
        }
    }
}
