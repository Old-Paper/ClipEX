// 职责：维护手动优先、可中止的 AI 单并发队列状态。
// 输入：显式识别任务、批量控制与剪辑软件状态。
// 输出：下一项工作或仅含计数及错误码的状态快照。
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::{
    cancel::CancelToken,
    models::{AiQueueAction, AiQueuePhase, AiQueueView, IpcError},
};

#[derive(Clone)]
pub(super) struct Task {
    pub asset: String,
    pub root: String,
    pub manual: bool,
    pub cancel: CancelToken,
    pub attempt: u8,
    pub not_before: Instant,
}

impl Task {
    pub fn new(asset: String, root: String, manual: bool) -> Self {
        Self {
            asset,
            root,
            manual,
            cancel: CancelToken::new(),
            attempt: 0,
            not_before: Instant::now(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Pause {
    #[default]
    None,
    User,
    Limit,
}

#[derive(Default)]
pub(super) struct Queue {
    pub running: bool,
    pub active: Option<Task>,
    manual: VecDeque<Task>,
    batch: VecDeque<Task>,
    batch_root: Option<String>,
    completed: u32,
    total: u32,
    pause: Pause,
    error: Option<&'static str>,
    last_batch_dispatch: Option<Instant>,
}

impl Queue {
    pub fn enqueue(&mut self, task: Task) {
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.asset == task.asset && !a.cancel.is_cancelled())
            || self.manual.iter().any(|a| a.asset == task.asset)
        {
            return;
        }
        {
            let count = self.batch.len();
            self.batch.retain(|item| item.asset != task.asset);
            if count != self.batch.len() {
                self.total = self.total.saturating_sub(1);
            }
        }
        self.error = None;
        self.manual.push_back(task);
    }

    pub fn start(&mut self, root: String, assets: Vec<String>) -> Result<(), IpcError> {
        if !self.batch.is_empty()
            || self
                .active
                .as_ref()
                .is_some_and(|a| !a.manual && !a.cancel.is_cancelled())
        {
            return Err(IpcError::new("ai_busy", "已有批量识别，请先完成或取消。"));
        }
        self.batch = assets
            .into_iter()
            .filter(|asset| {
                !self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.asset == *asset && !a.cancel.is_cancelled())
                    && !self.manual.iter().any(|a| a.asset == *asset)
            })
            .map(|asset| Task::new(asset, root.clone(), false))
            .collect();
        self.total = u32::try_from(self.batch.len()).unwrap_or(u32::MAX);
        self.completed = 0;
        self.batch_root = Some(root);
        self.pause = Pause::None;
        self.error = None;
        Ok(())
    }

    pub fn enqueue_selected(
        &mut self,
        candidates: Vec<(String, String)>,
        dry: bool,
    ) -> Result<usize, IpcError> {
        let tasks: Vec<_> = candidates
            .into_iter()
            .filter(|(id, _)| {
                !self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.asset == *id && !a.cancel.is_cancelled())
                    && !self
                        .manual
                        .iter()
                        .chain(&self.batch)
                        .any(|a| a.asset == *id)
            })
            .collect();
        if tasks.len() + self.batch.len() > 200 {
            return Err(IpcError::new(
                "mcp_ai_queue_full",
                "AI 批量待处理队列空间不足，请稍后重试。",
            ));
        }
        let count = tasks.len();
        if !dry && count != 0 {
            let continuing = !self.batch.is_empty()
                || self
                    .active
                    .as_ref()
                    .is_some_and(|a| !a.manual && !a.cancel.is_cancelled());
            if !continuing {
                self.completed = 0;
                self.total = 0;
                self.pause = Pause::None;
                self.error = None;
            }
            let root = &tasks[0].1;
            self.batch_root = ((!continuing || self.batch_root.as_ref() == Some(root))
                && tasks.iter().all(|(_, item_root)| item_root == root))
            .then(|| root.clone());
            self.batch.extend(
                tasks
                    .into_iter()
                    .map(|(id, root)| Task::new(id, root, false)),
            );
            self.total = self.total.saturating_add(count as u32);
        }
        Ok(count)
    }

    pub fn ready(&self, editor: bool, interval: Duration) -> bool {
        !self.manual.is_empty()
            || (self.batch_allowed(editor)
                && self
                    .batch_delay(interval)
                    .is_some_and(|delay| delay.is_zero()))
    }

    pub fn next(&mut self, editor: bool, interval: Duration) -> Option<Task> {
        let task = self.manual.pop_front().or_else(|| {
            if !self.batch_allowed(editor) || !self.batch_delay(interval)?.is_zero() {
                return None;
            }
            self.batch.pop_front()
        })?;
        self.active = Some(task.clone());
        Some(task)
    }

    pub fn batch_delay(&self, interval: Duration) -> Option<Duration> {
        let ready = self.batch.front()?.not_before;
        let ready = self
            .last_batch_dispatch
            .map_or(ready, |previous| ready.max(previous + interval));
        Some(ready.saturating_duration_since(Instant::now()))
    }

    pub fn mark_batch_dispatch(&mut self) {
        self.last_batch_dispatch = Some(Instant::now());
    }

    pub fn batch_allowed(&self, editor: bool) -> bool {
        self.pause == Pause::None && !editor
    }

    pub fn defer(&mut self, task: Task) {
        self.active = None;
        if !task.cancel.is_cancelled() {
            self.batch.push_front(task);
        }
    }

    pub fn finish(&mut self, task: &Task, error: Option<&'static str>) {
        self.active = None;
        if task.cancel.is_cancelled() {
            return;
        }
        if !task.manual {
            self.completed = self.completed.saturating_add(1);
        }
        self.error = error;
        if error == Some("ai_rate_limited") && !self.batch.is_empty() {
            self.pause = Pause::Limit;
        }
    }

    pub fn control(&mut self, action: AiQueueAction) {
        match action {
            AiQueueAction::Pause => self.pause = Pause::User,
            AiQueueAction::Resume => {
                self.pause = Pause::None;
                self.error = None;
            }
            AiQueueAction::Cancel => {
                if let Some(active) = &self.active {
                    if !active.manual {
                        active.cancel.cancel();
                    }
                }
                self.batch.clear();
                self.batch_root = None;
                self.total = 0;
                self.completed = 0;
                self.pause = Pause::None;
                self.error = None;
            }
        }
    }

    pub fn cancel_all(&mut self) {
        if let Some(active) = &self.active {
            active.cancel.cancel();
        }
        self.manual.clear();
        self.control(AiQueueAction::Cancel);
    }

    pub fn cancel_asset(&mut self, asset: &str) {
        if let Some(active) = &self.active {
            if active.asset == asset && !active.cancel.is_cancelled() {
                if !active.manual {
                    self.total = self.total.saturating_sub(1);
                }
                active.cancel.cancel();
            }
        }
        let count = self.batch.len();
        self.batch.retain(|item| item.asset != asset);
        if count != self.batch.len() {
            self.total = self.total.saturating_sub(1);
        }
        self.manual.retain(|task| task.asset != asset);
    }

    pub fn waiting(&self) -> bool {
        !self.manual.is_empty() || (!self.batch.is_empty() && self.pause == Pause::None)
    }

    pub fn view(&self, editor: bool) -> AiQueueView {
        let active = self.active.as_ref().filter(|a| !a.cancel.is_cancelled());
        let phase = if !self.batch.is_empty() && self.pause == Pause::Limit {
            AiQueuePhase::RateLimited
        } else if (!self.batch.is_empty() || active.is_some_and(|a| !a.manual))
            && self.pause == Pause::User
        {
            AiQueuePhase::Paused
        } else if active.is_some() || !self.manual.is_empty() {
            AiQueuePhase::Running
        } else if !self.batch.is_empty() && editor {
            AiQueuePhase::EditorPause
        } else if !self.batch.is_empty() {
            AiQueuePhase::Running
        } else {
            AiQueuePhase::Idle
        };
        AiQueueView {
            phase,
            root_id: self.batch_root.clone(),
            pending: u32::try_from(self.batch.len()).unwrap_or(u32::MAX),
            completed: self.completed,
            total: self.total,
            active_asset_id: active.map(|a| a.asset.clone()),
            active_manual: active.is_some_and(|a| a.manual),
            last_error_code: self.error.map(str::to_owned),
        }
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
