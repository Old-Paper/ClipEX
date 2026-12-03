// 职责：合并归档与文件通知，串行处理单路径媒体任务。
// 输入：最终落盘路径及可重试的忙碌或文件占用结果。
// 输出：去重、限量及退避的索引任务；已提交的媒体事件。
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::state::AppState;

use super::{live_events, live_index, live_watch::LiveWatch, paths};

const DEBOUNCE: Duration = Duration::from_millis(400);
const FILE_BACKOFF: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(1500)];
const GUARD_WAIT: Duration = Duration::from_secs(2);
const MAX_AGE: Duration = Duration::from_secs(30 * 60);
const MAX_PENDING: usize = 256;

struct Job {
    path: PathBuf,
    due: Instant,
    expires: Instant,
    attempts: usize,
}

#[derive(Default)]
struct Pending {
    jobs: HashMap<String, Job>,
    running: bool,
    stopped: bool,
}

#[derive(Default)]
struct Queue {
    pending: Mutex<Pending>,
    wake: Notify,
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
            move |path| {
                let app = handle.lock().unwrap().clone();
                if let Some(app) = app {
                    schedule(&app, &queue, path, false);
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
        let mut pending = self.queue.pending.lock().unwrap();
        pending.stopped = true;
        pending.jobs.clear();
        drop(pending);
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
    service
        .watch
        .set_roots(roots.into_iter().filter_map(|root| {
            let path = paths::current_root(&root.display_path, &root.path_key).ok()?;
            paths::reject_private_overlap(&path, &s.data_dir).ok()?;
            Some(path)
        }));
}

pub(crate) fn filed(app: &AppHandle, path: PathBuf) {
    if let Some(service) = app.try_state::<LiveMedia>() {
        schedule(app, &service.queue, path, true);
    }
}

fn schedule(app: &AppHandle, queue: &Arc<Queue>, path: PathBuf, preferred: bool) {
    let Ok(key) = paths::path_key(&path) else {
        return;
    };
    let mut pending = queue.pending.lock().unwrap();
    if pending.stopped || !pending.insert(key, path, preferred, Instant::now()) {
        return;
    }
    if !pending.running {
        pending.running = true;
        tauri::async_runtime::spawn(run(app.clone(), queue.clone()));
    }
    queue.wake.notify_one();
}

impl Pending {
    fn insert(&mut self, key: String, path: PathBuf, preferred: bool, now: Instant) -> bool {
        if let Some(job) = self.jobs.get_mut(&key) {
            job.due = now + DEBOUNCE;
            job.path = path;
        } else {
            if self.jobs.len() >= MAX_PENDING {
                if !preferred {
                    return false;
                }
                if let Some(key) = self.jobs.keys().next().cloned() {
                    self.jobs.remove(&key);
                }
            }
            self.jobs.insert(
                key,
                Job {
                    path,
                    due: now + DEBOUNCE,
                    expires: now + MAX_AGE,
                    attempts: 0,
                },
            );
        }
        true
    }

    fn retry(&mut self, key: String, mut job: Job, due: Instant) {
        if let Some(next) = self.jobs.get_mut(&key) {
            next.attempts = job.attempts;
            next.expires = job.expires;
            next.due = next.due.max(due);
        } else if self.jobs.len() < MAX_PENDING {
            job.due = due;
            self.jobs.insert(key, job);
        }
    }
}

enum Next {
    Stop,
    Sleep(Instant),
    Run(String, Job),
}

fn next(queue: &Queue) -> Next {
    let now = Instant::now();
    let mut pending = queue.pending.lock().unwrap();
    pending.jobs.retain(|_, job| job.expires > now);
    let Some((key, job)) = pending.jobs.iter().min_by_key(|(_, job)| job.due) else {
        pending.running = false;
        return Next::Stop;
    };
    if job.due > now {
        return Next::Sleep(job.due.min(job.expires));
    }
    let key = key.clone();
    let job = pending.jobs.remove(&key).unwrap();
    Next::Run(key, job)
}

async fn run(app: AppHandle, queue: Arc<Queue>) {
    loop {
        let (key, mut job) = match next(&queue) {
            Next::Stop => return,
            Next::Sleep(until) => {
                tokio::select! {
                    _ = tokio::time::sleep_until(until.into()) => {},
                    _ = queue.wake.notified() => {},
                }
                continue;
            }
            Next::Run(key, job) => (key, job),
        };
        let worker = app.clone();
        let path = job.path.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            live_index::index(&worker.state::<AppState>(), &path)
        })
        .await;
        let retry = match result {
            Ok(Ok(Some(update))) => {
                let id = update.asset_id.clone();
                live_events::publish(&app, update);
                app.state::<AppState>().enrichment.enqueue(id);
                None
            }
            Ok(Err(retry)) => Some(retry),
            _ => None,
        };
        let Some(delay) = retry.and_then(|retry| retry_delay(retry, &mut job.attempts)) else {
            continue;
        };
        let mut pending = queue.pending.lock().unwrap();
        if !pending.stopped {
            pending.retry(key, job, Instant::now() + delay);
        }
    }
}

fn retry_delay(reason: live_index::Retry, attempts: &mut usize) -> Option<Duration> {
    match reason {
        live_index::Retry::Busy => Some(GUARD_WAIT),
        live_index::Retry::File => {
            let delay = FILE_BACKOFF.get(*attempts).copied();
            *attempts += 1;
            delay
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_key_coalesces_notifications_and_defers_until_last_write_quiets() {
        let now = Instant::now();
        let mut pending = Pending::default();
        let path = PathBuf::from("song.mp3");
        pending.insert("song".into(), path.clone(), false, now);
        let later = now + Duration::from_millis(180);
        pending.insert("song".into(), path, true, later);
        assert_eq!(pending.jobs.len(), 1);
        assert_eq!(pending.jobs["song"].due, later + DEBOUNCE);
    }

    #[test]
    fn transient_file_failure_gets_two_backoffs_without_charging_guard_wait() {
        use live_index::Retry::{Busy, File};
        let mut attempts = 0;
        assert_eq!(
            retry_delay(File, &mut attempts),
            Some(Duration::from_millis(500))
        );
        assert_eq!(retry_delay(Busy, &mut attempts), Some(GUARD_WAIT));
        assert_eq!(
            retry_delay(File, &mut attempts),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(retry_delay(File, &mut attempts), None);
    }
}
