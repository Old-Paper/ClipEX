// 职责：串联守护状态、后台任务取消、闲时钩子与监控线程生命周期。
// 输入：配置更新、系统采样、IPC 工作申请与退出信号。
// 输出：线程安全状态快照、可取消工作租约及唯一的闲时投递。
use std::{
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

use crate::{
    cancel::CancelToken,
    hooks::{HookBus, IdleBudget},
    models::{AppSettings, GuardStatus, IpcError},
};

use super::{monitor::Monitor, sample::Sampler};

pub struct Guard {
    inner: Mutex<Inner>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

struct Inner {
    monitor: Monitor,
    settings: AppSettings,
    stopped: bool,
    next_work_id: u64,
    work: Vec<(u64, CancelToken, bool)>,
    idle_token: Option<CancelToken>,
    idle_delivered: bool,
}

pub struct Work<'a> {
    guard: &'a Guard,
    id: u64,
    pub cancel: CancelToken,
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        self.guard
            .inner
            .lock()
            .unwrap()
            .work
            .retain(|(id, _, _)| *id != self.id);
    }
}

impl Inner {
    fn react(&mut self) {
        let status = self.monitor.status();
        for (_, token, allow_editor) in &self.work {
            if self.stopped || status.memory_shedding || (status.editor_active && !allow_editor) {
                token.cancel();
            }
        }
        if !status.idle_ready || self.stopped {
            if let Some(token) = self.idle_token.take() {
                token.cancel();
            }
            self.idle_delivered = false;
        }
    }
}

impl Guard {
    pub fn new(settings: AppSettings) -> Self {
        Self {
            inner: Mutex::new(Inner {
                monitor: Monitor::new(&settings),
                settings,
                stopped: false,
                next_work_id: 0,
                work: Vec::new(),
                idle_token: None,
                idle_delivered: false,
            }),
            worker: Mutex::new(None),
        }
    }

    pub fn status(&self) -> GuardStatus {
        self.inner.lock().unwrap().monitor.status().clone()
    }

    pub fn reconfigure(&self, settings: AppSettings) {
        let mut state = self.inner.lock().unwrap();
        state.monitor.reconfigure(&settings);
        state.settings = settings;
        state.react();
    }

    pub fn begin_work(&self) -> Result<Work<'_>, IpcError> {
        self.begin_sync_work(CancelToken::new())
    }

    pub(crate) fn begin_sync_work(&self, cancel: CancelToken) -> Result<Work<'_>, IpcError> {
        self.begin_work_with(cancel, false)
    }

    pub(crate) fn begin_enrichment(&self, cancel: CancelToken) -> Result<Work<'_>, IpcError> {
        self.begin_work_with(cancel, true)
    }

    fn begin_work_with(
        &self,
        cancel: CancelToken,
        allow_editor: bool,
    ) -> Result<Work<'_>, IpcError> {
        let mut state = self.inner.lock().unwrap();
        let status = state.monitor.status();
        if state.stopped || status.memory_shedding || (status.editor_active && !allow_editor) {
            return Err(IpcError::new(
                "guard_paused",
                if state.stopped {
                    "ClipEX 正在退出，无法启动后台任务。"
                } else if status.editor_active {
                    "检测到剪辑软件运行，已暂停扫描和补提主色。"
                } else {
                    "内存达到降载水位，已暂停扫描和补提主色。"
                },
            ));
        }
        let id = state.next_work_id;
        state.next_work_id += 1;
        state.work.push((id, cancel.clone(), allow_editor));
        Ok(Work {
            guard: self,
            id,
            cancel,
        })
    }

    pub fn start(self: &Arc<Self>, hooks: HookBus) -> std::io::Result<()> {
        let mut sampler = Sampler::new();
        // Seed the editor gate before opening IPC. CPU needs two distinct samples.
        let first = sampler.poll();
        self.apply(first);
        let guard = self.clone();
        *self.worker.lock().unwrap() = Some(
            thread::Builder::new()
                .name("clipex-guard".into())
                .spawn(move || guard.run(sampler, hooks))?,
        );
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn observe_editor_for_test(&self, name: &str) {
        self.apply(super::sample::Sample {
            editors: Some(vec![name.to_owned()]),
            resources: None,
        });
    }

    fn apply(&self, sample: super::sample::Sample) {
        let mut state = self.inner.lock().unwrap();
        if state.stopped {
            return;
        }
        let Inner {
            monitor, settings, ..
        } = &mut *state;
        // Measure RSS first so an incoming editor uses this round's measurement.
        if let Some(stats) = sample.resources {
            monitor.sample_resources(stats.rss, stats.idle_secs, stats.cpu, settings);
        }
        if let Some(names) = sample.editors {
            let blacklist: std::collections::HashSet<_> = settings
                .blacklist_processes
                .iter()
                .map(String::as_str)
                .chain(super::BUILTIN_EDITOR_PROCESSES.iter().copied())
                .map(str::to_lowercase)
                .collect();
            let found = names
                .into_iter()
                .find(|process| blacklist.contains(&process.to_lowercase()));
            monitor.sample_editor(found, settings);
        }
        state.react();
    }

    fn run(&self, mut sampler: Sampler, hooks: HookBus) {
        let mut idle_worker: Option<JoinHandle<()>> = None;
        loop {
            if self.inner.lock().unwrap().stopped {
                break;
            }
            self.apply(sampler.poll());
            if idle_worker
                .as_ref()
                .is_some_and(|worker| worker.is_finished())
            {
                if idle_worker.take().unwrap().join().is_err() {
                    eprintln!("warning: ClipEX idle hook panicked");
                }
            }
            if idle_worker.is_none() {
                idle_worker = self.dispatch_idle(&hooks);
            }
            thread::park_timeout(sampler.wait());
        }
        if let Some(worker) = idle_worker {
            let _ = worker.join();
        }
    }

    fn dispatch_idle(&self, bus: &HookBus) -> Option<JoinHandle<()>> {
        let mut state = self.inner.lock().unwrap();
        if state.stopped || !state.monitor.status().idle_ready || state.idle_delivered {
            return None;
        }
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let budget = IdleBudget {
            max_duration_ms: 2_000,
            memory_headroom_bytes: state.monitor.memory_headroom(),
        };
        let bus = bus.clone();
        match thread::Builder::new()
            .name("clipex-idle".into())
            .spawn(move || bus.on_idle_tick(budget, &token))
        {
            Ok(worker) => {
                state.idle_token = Some(cancel);
                state.idle_delivered = true;
                Some(worker)
            }
            Err(err) => {
                eprintln!("warning: ClipEX idle hook could not start: {err}");
                None
            }
        }
    }

    pub fn stop(&self) {
        {
            let mut state = self.inner.lock().unwrap();
            state.stopped = true;
            state.react();
        }
        #[cfg(windows)]
        super::job::stop_all();
        if let Some(worker) = self.worker.lock().unwrap().take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}
