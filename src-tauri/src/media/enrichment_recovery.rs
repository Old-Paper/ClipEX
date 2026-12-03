// 职责：以 DB 中的持久待处理标记分页恢复丢失的队列项。
// 输入：应用挂载库、队列剩余容量和溢出/启动通知。
// 输出：有限页的就绪后台任务，不占用探测工作线程。
use super::*;

impl EnrichmentQueue {
    pub(super) async fn recover(self, app: AppHandle) {
        const PAGE: usize = 64;
        const SWEEP: Duration = Duration::from_secs(120);
        let mut sweep = tokio::time::interval_at(tokio::time::Instant::now() + SWEEP, SWEEP);
        sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let periodic = tokio::select! {
                _ = sweep.tick() => true,
                _ = self.0.recovery.notified() => false,
            };
            let after = {
                let mut p = self.0.pending.lock().unwrap();
                if p.stopped {
                    return;
                }
                if periodic && p.cursor.is_none() {
                    p.cursor = Some(String::new());
                }
                if p.status.paused || p.waiting.len() > MAX_QUEUE - PAGE {
                    continue;
                }
                let Some(after) = p.cursor.take() else {
                    continue;
                };
                p.checking = true;
                after
            };
            let worker = app.clone();
            let cursor = after.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                worker
                    .state::<AppState>()
                    .db
                    .pending_enrichment(&cursor, PAGE)
            })
            .await;
            if !matches!(result, Ok(Ok(_))) {
                tokio::time::sleep(PRESSURE_DELAY).await;
            }
            let mut p = self.0.pending.lock().unwrap();
            p.checking = false;
            if p.stopped {
                return;
            }
            p.cursor = match result {
                Ok(Ok(ids)) => {
                    let tail = (ids.len() == PAGE).then(|| ids.last().unwrap().clone());
                    for id in ids {
                        if p.running.contains_key(&id) {
                            continue;
                        }
                        if p.waiting.len() >= MAX_QUEUE {
                            p.rescan = true;
                            break;
                        }
                        p.waiting
                            .entry(id)
                            .and_modify(|job| job.hinted = false)
                            .or_insert_with(|| Job::new(false));
                    }
                    tail.or_else(|| std::mem::take(&mut p.rescan).then(String::new))
                }
                _ => Some(after),
            };
            drop(p);
            self.changed();
        }
    }
}
