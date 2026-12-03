// 职责：合并完整快扫后的历史整理任务，后台单工低频执行。
// 输入：已扫描挂载根的 UUID、应用工作许可和历史标记。
// 输出：安全匹配与持久导入通知；不保存外部来源路径或扩大挂载范围。
use super::automatic::{self, Attempt};
use crate::{hooks::HookSubscriber, models::IpcError, state::AppState};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;

const MAX_ROOTS: usize = 1024;
const TTL: Duration = Duration::from_secs(30 * 60);
const DELAY: Duration = Duration::from_millis(750);

struct Job {
    due: Instant,
    deadline: Instant,
    retries: u32,
    identity: Option<String>,
    running: bool,
    again: bool,
}

#[derive(Default)]
struct Queue {
    roots: HashMap<String, Job>,
    running: bool,
}

pub(crate) struct HistoricalJobs {
    app: AppHandle,
    queue: Arc<Mutex<Queue>>,
    wake: Arc<Notify>,
}

impl HistoricalJobs {
    pub(crate) fn new(app: AppHandle) -> Self {
        Self {
            app,
            queue: Default::default(),
            wake: Default::default(),
        }
    }
}

impl HookSubscriber for HistoricalJobs {
    fn on_root_index_complete(&self, root: &str) {
        let mut q = self.queue.lock().unwrap();
        let now = Instant::now();
        if let Some(job) = q.roots.get_mut(root) {
            job.again |= job.running;
            job.deadline = now + TTL;
            return;
        }
        if q.roots.len() >= MAX_ROOTS {
            eprintln!("ClipEX: historical metadata queue full; retry on next full scan");
            return;
        }
        q.roots.insert(
            root.to_owned(),
            Job {
                due: now + DELAY,
                deadline: now + TTL,
                retries: 0,
                identity: None,
                running: false,
                again: false,
            },
        );
        if !q.running {
            q.running = true;
            tauri::async_runtime::spawn(run(
                self.app.clone(),
                self.queue.clone(),
                self.wake.clone(),
            ));
        }
        self.wake.notify_one();
    }
}

async fn run(app: AppHandle, queue: Arc<Mutex<Queue>>, wake: Arc<Notify>) {
    loop {
        let next = {
            let mut q = queue.lock().unwrap();
            let now = Instant::now();
            q.roots.retain(|_, j| j.deadline > now);
            let Some((id, job)) = q.roots.iter_mut().min_by_key(|(_, j)| j.due) else {
                q.running = false;
                return;
            };
            if job.due > now {
                Err(job.due)
            } else {
                job.running = true;
                Ok((id.clone(), job.identity.clone()))
            }
        };
        let (root, identity) = match next {
            Ok(next) => next,
            Err(due) => {
                tokio::select! { _ = tokio::time::sleep_until(due.into()) => {}, _ = wake.notified() => {} }
                continue;
            }
        };
        let handle = app.clone();
        let id = root.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            step(handle.state::<AppState>().inner(), &id, identity)
        })
        .await;
        let status = match result {
            Ok(Ok(status)) => status,
            Ok(Err(err)) if matches!(err.code.as_str(), "guard_paused" | "folder_busy") => {
                Attempt::Retry
            }
            Ok(Err(err)) => {
                automatic::report(&err);
                Attempt::Done
            }
            Err(_) => Attempt::Done,
        };
        {
            let mut q = queue.lock().unwrap();
            let job = q.roots.get_mut(&root).expect("only worker removes jobs");
            job.running = false;
            if matches!(status, Attempt::Done) && !job.again {
                q.roots.remove(&root);
            } else {
                if let Attempt::Identity(id) = status {
                    job.identity = Some(id);
                }
                job.retries = (job.retries + 1).min(6);
                job.due = Instant::now() + Duration::from_secs(1 << job.retries);
                job.again = false;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn step(s: &AppState, root: &str, identity: Option<String>) -> Result<Attempt, IpcError> {
    let work = s.guard.begin_work()?;
    if let Some(id) = identity {
        let still_pending: bool = s.db.read(|conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM assets a JOIN locations l USING(asset_id)
              WHERE l.root_id=?1 AND l.missing=0 AND a.asset_id=?2 AND a.fingerprint=?3)",
                rusqlite::params![root, id, crate::db::enrichment::PENDING_FINGERPRINT],
                |r| r.get(0),
            )?)
        })?;
        if still_pending {
            return Ok(Attempt::Identity(id));
        }
    }
    automatic::run(s, root, &work.cancel)
}
