// 职责：维护同步聚合进度并通知已提交的目录顺序变化。
// 输入：阶段、脱敏计数、单飞租约边界及目录顺序提交信号。
// 输出：节流进度通知、即时目录顺序通知及可轮询的状态快照。
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use super::super::progress::Counters;
use super::{Slot, SyncEngine};
use crate::models::{SyncProgress, SyncProgressPhase};

pub(in crate::sync) type Reporter = Arc<dyn Fn(Update) + Send + Sync>;
pub(in crate::sync) type Sink = Arc<dyn Fn(Option<SyncProgress>) + Send + Sync>;

pub(in crate::sync) enum Update {
    Root { index: u32, total: u32 },
    Stats(Counters),
    FinishedCommand,
}

#[derive(Default)]
pub(super) struct Delivery {
    sink: Option<Sink>,
    folder_order_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    emitted: Option<(Instant, SyncProgress)>,
    completed: Counters,
    current: Counters,
    generation: u64,
}

impl Delivery {
    pub(super) fn begin(&mut self, latest: &mut Option<SyncProgress>, phase: SyncProgressPhase) {
        if latest.is_some_and(|value| value.phase == phase) {
            return;
        }
        self.completed = Counters::default();
        self.current = Counters::default();
        *latest = Some(SyncProgress {
            phase,
            ..Default::default()
        });
        self.emit(*latest, Instant::now());
    }

    fn accept(&mut self, latest: &mut Option<SyncProgress>, update: Update, now: Instant) {
        let Some(progress) = latest else { return };
        match update {
            Update::Root { index, total } => {
                progress.root_index = index;
                progress.root_total = total;
            }
            Update::Stats(stats) => {
                self.current.bytes = self.current.bytes.max(stats.bytes);
                self.current.total_bytes = self.current.total_bytes.max(stats.total_bytes);
                self.current.transfers = self.current.transfers.max(stats.transfers);
                self.current.total_transfers =
                    self.current.total_transfers.max(stats.total_transfers);
            }
            Update::FinishedCommand => {
                self.completed = self.completed.plus(std::mem::take(&mut self.current));
            }
        }
        let totals = self.completed.plus(self.current);
        progress.done_bytes = totals.bytes;
        progress.total_bytes = totals.total_bytes;
        progress.done_files = totals.transfers;
        progress.total_files = totals.total_transfers;
        progress.percent = totals.percent();
        self.emit(*latest, now);
    }

    fn emit(&mut self, latest: Option<SyncProgress>, now: Instant) {
        let (Some(sink), Some(progress)) = (&self.sink, latest) else {
            return;
        };
        if self.emitted.is_some_and(|(last, previous)| {
            progress == previous || now.saturating_duration_since(last) < Duration::from_millis(250)
        }) {
            return;
        }
        self.emitted = Some((now, progress));
        sink(Some(progress));
    }

    pub(super) fn clear(&mut self, latest: &mut Option<SyncProgress>) {
        *latest = None;
        self.emitted = None;
        self.generation = self.generation.wrapping_add(1);
        if let Some(sink) = &self.sink {
            sink(None);
        }
    }
}

impl SyncEngine {
    pub(crate) fn set_progress_sink(&self, sink: Sink) {
        self.inner.lock().unwrap().delivery.sink = Some(sink);
    }

    pub(crate) fn set_folder_order_sink(&self, sink: Arc<dyn Fn() + Send + Sync>) {
        self.inner.lock().unwrap().delivery.folder_order_sink = Some(sink);
    }

    pub(in crate::sync) fn folder_orders_changed(&self) {
        let sink = {
            let mut inner = self.inner.lock().unwrap();
            let revision = &mut inner.status.folder_order_revision;
            *revision = revision.wrapping_add(1);
            inner.delivery.folder_order_sink.clone()
        };
        if let Some(sink) = sink {
            sink();
        }
    }

    pub(in crate::sync) fn reporter(&self) -> Reporter {
        let inner = Arc::downgrade(&self.inner);
        let generation = self.inner.lock().unwrap().delivery.generation;
        Arc::new(move |update| {
            let Some(inner) = inner.upgrade() else { return };
            let mut inner = inner.lock().unwrap();
            if inner.delivery.generation != generation
                || !matches!(&inner.active, Some((Slot::Transfer, _)))
            {
                return;
            }
            let super::Inner {
                delivery, status, ..
            } = &mut *inner;
            delivery.accept(&mut status.progress, update, Instant::now());
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn coalesces_events_keeps_latest_and_clears_without_waiting() {
        let history = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&history);
        let mut delivery = Delivery {
            sink: Some(Arc::new(move |value| sink.lock().unwrap().push(value))),
            ..Default::default()
        };
        let mut latest = None;
        delivery.begin(&mut latest, SyncProgressPhase::SyncMedia);
        let start = delivery.emitted.unwrap().0;
        delivery.accept(&mut latest, Update::Root { index: 1, total: 2 }, start);
        let stats = Counters {
            bytes: 50,
            total_bytes: 100,
            transfers: 1,
            total_transfers: 2,
        };
        delivery.accept(
            &mut latest,
            Update::Stats(stats),
            start + Duration::from_millis(200),
        );
        assert_eq!(latest.unwrap().percent, Some(50));
        assert_eq!(history.lock().unwrap().len(), 1);
        delivery.accept(
            &mut latest,
            Update::Stats(stats),
            start + Duration::from_millis(250),
        );
        delivery.accept(
            &mut latest,
            Update::Stats(stats),
            start + Duration::from_secs(1),
        );
        assert_eq!(history.lock().unwrap().len(), 2);
        delivery.accept(
            &mut latest,
            Update::FinishedCommand,
            start + Duration::from_secs(1),
        );
        delivery.accept(
            &mut latest,
            Update::Root { index: 2, total: 2 },
            start + Duration::from_secs(2),
        );
        assert_eq!(latest.unwrap().done_bytes, 50);
        delivery.clear(&mut latest);
        assert!(latest.is_none());
        assert_eq!(history.lock().unwrap().last(), Some(&None));
    }
}
