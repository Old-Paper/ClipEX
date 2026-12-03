// 职责：处理后台 worker 的结果并更新调度与脱敏进度。
// 输入：工作代次、分类结果及待重试队列。
// 输出：有界退避、终态计数和已提交的元数据事件。
use super::*;

impl EnrichmentQueue {
    pub(super) fn finish(&self, app: &AppHandle, id: String, mut job: Job, result: Outcome) {
        let mut p = self.0.pending.lock().unwrap();
        p.running.remove(&id);
        let mut event = None;
        let delay = match result {
            Outcome::Busy => Some(PRESSURE_DELAY),
            failure @ (Outcome::Locked | Outcome::Inaccessible | Outcome::TimedOut) => {
                let delay = RETRY.get(job.attempts).copied();
                job.attempts += 1;
                job.hinted = false;
                if delay.is_none() {
                    let count = match failure {
                        Outcome::Locked => &mut p.status.locked,
                        Outcome::Inaccessible => &mut p.status.inaccessible,
                        _ => &mut p.status.timed_out,
                    };
                    *count = count.saturating_add(1);
                }
                delay
            }
            Outcome::Rebound(update) => {
                event = Some(update);
                None
            }
            Outcome::Published(update) => {
                use crate::models::ThumbStatus::{Failed, Pending, Ready, Unsupported};
                let count = match update.thumb_status {
                    Ready => &mut p.status.completed,
                    Failed => &mut p.status.failed,
                    Pending | Unsupported => &mut p.status.skipped,
                };
                *count = count.saturating_add(1);
                event = Some(update);
                None
            }
            Outcome::Failed => {
                p.status.failed = p.status.failed.saturating_add(1);
                None
            }
            Outcome::Skipped => {
                p.status.skipped = p.status.skipped.saturating_add(1);
                None
            }
            Outcome::Absent => None,
        };
        if let Some(delay) = delay.filter(|_| !p.stopped) {
            job.due = Instant::now() + delay;
            p.waiting.entry(id).or_insert(job);
        }
        drop(p);
        if let Some(update) = event {
            let rebound = update.replaced_asset_id.is_some().then(|| update.asset_id.clone());
            live_events::publish(app, update);
            if let Some(asset_id) = rebound {
                self.enqueue(asset_id);
            }
        }
        self.changed();
    }
}
