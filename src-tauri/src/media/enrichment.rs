// 职责：限制后台补齐并发，恢复待处理项并响应视口/悬停与托盘。
// 输入：已落库的素材 UUID、主窗优先级提示、工作结果及暂停命令。
// 输出：两个后台 worker、退避调度和合并后的脱敏进度。
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::{cancel::CancelToken, commands::media::MediaEnrichmentStatus, state::AppState};

use super::{
    enrichment_work::{self, Outcome},
    live_events,
};

#[path = "enrichment_recovery.rs"]
mod recovery;
#[path = "enrichment_results.rs"]
mod results;
#[cfg(test)]
#[path = "enrichment_tests.rs"]
mod tests;

const MAX_QUEUE: usize = 256;
const VISIBLE_LIMIT: usize = 64;
const WORKERS: usize = 2;
const RETRY: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(1500)];
const PRESSURE_DELAY: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Pending {
    waiting: HashMap<String, Job>,
    running: HashMap<String, CancelToken>,
    visible: HashSet<String>,
    hover: Option<String>,
    checking: bool,
    cursor: Option<String>,
    rescan: bool,
    active: bool,
    stopped: bool,
    manual_paused: bool,
    tray_paused: bool,
    status: MediaEnrichmentStatus,
}

impl Pending {
    fn update_pause(&mut self) {
        let paused = self.manual_paused || self.tray_paused;
        if paused && !self.status.paused {
            self.running.values().for_each(CancelToken::cancel);
        }
        self.status.paused = paused;
    }
}

#[derive(Default)]
struct Shared {
    pending: Mutex<Pending>,
    wake: Notify,
    recovery: Notify,
    status_changed: Notify,
    tools: enrichment_work::ToolCache,
}

#[derive(Clone, Default)]
pub(crate) struct EnrichmentQueue(Arc<Shared>);

struct Job {
    due: Instant,
    attempts: usize,
    hinted: bool,
}

impl Job {
    fn new(hinted: bool) -> Self {
        Self {
            due: Instant::now(),
            attempts: 0,
            hinted,
        }
    }
}

impl EnrichmentQueue {
    pub(super) fn tools(
        &self,
        sidecar: Option<&std::path::Path>,
        cancel: &CancelToken,
    ) -> Arc<super::probe::MediaTools> {
        self.0.tools.get(sidecar, cancel)
    }

    pub(crate) fn start(&self, app: &AppHandle) {
        {
            let mut pending = self.0.pending.lock().unwrap();
            if pending.active || pending.stopped {
                return;
            }
            pending.active = true;
            pending.cursor = Some(String::new());
        }
        for _ in 0..WORKERS {
            tauri::async_runtime::spawn(self.clone().run(app.clone()));
        }
        tauri::async_runtime::spawn(self.clone().recover(app.clone()));
        tauri::async_runtime::spawn(self.clone().emit_progress(app.clone()));
        self.changed();
    }

    pub(crate) fn enqueue(&self, id: String) {
        let mut p = self.0.pending.lock().unwrap();
        if p.stopped {
            return;
        }
        if let Some(job) = p.waiting.get_mut(&id) {
            job.hinted = false;
        } else if p.waiting.len() < MAX_QUEUE {
            p.waiting.insert(id, Job::new(false));
        } else if p.cursor.is_some() || p.checking {
            p.rescan = true;
        } else {
            p.cursor = Some(String::new());
        }
        drop(p);
        self.changed();
    }

    pub(crate) fn prioritize(&self, ids: Vec<String>, hover: Option<String>) {
        let valid = |id: &String| crate::identity::validate_uuid(id).is_ok();
        let mut p = self.0.pending.lock().unwrap();
        // A hint can reorder existing work or request a bounded, read-only UUID check.
        // Discard stale speculative entries; queued and delayed retries remain durable.
        let visible = ids
            .into_iter()
            .take(VISIBLE_LIMIT)
            .filter(valid)
            .collect::<HashSet<_>>();
        let hover = hover.filter(valid);
        if p.stopped || (p.visible == visible && p.hover == hover) {
            return;
        }
        let introduced = hover
            .iter()
            .chain(visible.iter())
            .filter(|id| p.hover.as_ref() != Some(*id) && !p.visible.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        p.waiting
            .retain(|id, job| !job.hinted || hover.as_ref() == Some(id) || visible.contains(id));
        p.visible = visible;
        p.hover = hover;
        for id in introduced {
            if !p.running.contains_key(&id) {
                p.waiting.entry(id).or_insert_with(|| Job::new(true));
            }
        }
        drop(p);
        self.changed();
    }

    pub(crate) fn status(&self) -> MediaEnrichmentStatus {
        let p = self.0.pending.lock().unwrap();
        MediaEnrichmentStatus {
            queued: p.waiting.values().filter(|job| !job.hinted).count() as u32,
            running: !p.running.is_empty(),
            ..p.status
        }
    }

    pub(crate) fn toggle_paused(&self) -> bool {
        let mut p = self.0.pending.lock().unwrap();
        p.manual_paused = !p.manual_paused;
        p.update_pause();
        let manual = p.manual_paused;
        drop(p);
        self.changed();
        manual
    }

    pub(crate) fn set_tray_paused(&self, paused: bool) {
        let mut p = self.0.pending.lock().unwrap();
        p.tray_paused = paused;
        p.update_pause();
        drop(p);
        self.changed();
    }

    pub(crate) fn stop(&self) {
        let mut p = self.0.pending.lock().unwrap();
        p.stopped = true;
        p.waiting.clear();
        p.running.values().for_each(CancelToken::cancel);
        drop(p);
        self.changed();
    }

    fn changed(&self) {
        self.0.wake.notify_waiters();
        self.0.recovery.notify_one();
        self.0.status_changed.notify_one();
    }

    fn next(&self) -> Next {
        let mut p = self.0.pending.lock().unwrap();
        if p.stopped {
            return Next::Stop;
        }
        if p.status.paused {
            return Next::Wait(None);
        }
        let now = Instant::now();
        let eligible = || {
            p.waiting
                .iter()
                .filter(|(id, _)| !p.running.contains_key(*id))
        };
        let pick = eligible()
            .filter(|(_, job)| job.due <= now)
            .min_by_key(|(id, job)| {
                let tier = if p.hover.as_ref() == Some(*id) {
                    0
                } else if p.visible.contains(*id) {
                    1
                } else {
                    2
                };
                (tier, job.due, *id)
            });
        let Some((id, _)) = pick else {
            return Next::Wait(eligible().map(|(_, job)| job.due).min());
        };
        let id = id.clone();
        let job = p.waiting.remove(&id).unwrap();
        let cancel = CancelToken::new();
        p.running.insert(id.clone(), cancel.clone());
        Next::Work(id, job, cancel)
    }

    async fn run(self, app: AppHandle) {
        loop {
            let wake = self.0.wake.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let (id, job, cancel) = match self.next() {
                Next::Stop => return,
                Next::Wait(Some(until)) => {
                    tokio::select! { _ = wake => {}, _ = tokio::time::sleep_until(until.into()) => {} }
                    continue;
                }
                Next::Wait(None) => {
                    wake.await;
                    continue;
                }
                Next::Work(id, job, cancel) => (id, job, cancel),
            };
            self.changed();
            let worker = app.clone();
            let work_id = id.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                enrichment_work::run(&worker.state::<AppState>(), &work_id, &cancel)
            })
            .await
            .unwrap_or(Outcome::Failed);
            self.finish(&app, id, job, result);
        }
    }

    async fn emit_progress(self, app: AppHandle) {
        loop {
            self.0.status_changed.notified().await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            if self.0.pending.lock().unwrap().stopped {
                return;
            }
            live_events::publish_status(&app, self.status());
        }
    }
}

enum Next {
    Stop,
    Wait(Option<Instant>),
    Work(String, Job, CancelToken),
}

#[cfg(all(test, windows))]
#[path = "enrichment_lock_tests.rs"]
mod lock_tests;
