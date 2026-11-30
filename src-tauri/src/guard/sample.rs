// 职责：按不同周期读取进程树 RSS、剪辑进程、键鼠闲时和全局 CPU。
// 输入：本进程 PID、sysinfo 快照、单调时钟。
// 输出：到期的资源/进程快照；缺失资源采样不准入闲时任务。
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use super::idle::input_idle_seconds;

const RESOURCE_PERIOD: Duration = Duration::from_secs(2);
const EDITOR_PERIOD: Duration = Duration::from_secs(5);

pub(super) struct Resources {
    pub rss: Option<u64>,
    pub idle_secs: Option<u64>,
    pub cpu: Option<f32>,
}

pub(super) struct Sample {
    pub resources: Option<Resources>,
    pub editors: Option<Vec<String>>,
}

pub(super) struct Sampler {
    sys: System,
    root: Pid,
    resources_due: Instant,
    editor_due: Instant,
    cpu_seeded: bool,
}

impl Sampler {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            sys: System::new(),
            root: Pid::from_u32(std::process::id()),
            resources_due: now,
            editor_due: now,
            cpu_seeded: false,
        }
    }

    pub fn poll(&mut self) -> Sample {
        let now = Instant::now();
        let take_resources = now >= self.resources_due;
        let take_editors = now >= self.editor_due;
        if !take_resources && !take_editors {
            return Sample {
                resources: None,
                editors: None,
            };
        }
        let kind = if take_resources {
            ProcessRefreshKind::nothing().with_memory()
        } else {
            ProcessRefreshKind::nothing()
        };
        let updated = self
            .sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let resources = take_resources.then(|| {
            self.resources_due = now + RESOURCE_PERIOD;
            self.sys.refresh_cpu_usage();
            let cpu = self.cpu_seeded.then(|| self.sys.global_cpu_usage());
            self.cpu_seeded = true;
            Resources {
                rss: (updated != 0).then(|| self.tree_rss()).flatten(),
                idle_secs: input_idle_seconds(),
                cpu,
            }
        });
        let editors = if take_editors {
            self.editor_due = now + EDITOR_PERIOD;
            (updated != 0 && self.sys.process(self.root).is_some()).then(|| {
                self.sys
                    .processes()
                    .values()
                    .map(|p| p.name().to_string_lossy().into_owned())
                    .collect()
            })
        } else {
            None
        };
        Sample { resources, editors }
    }

    pub fn wait(&self) -> Duration {
        self.resources_due
            .min(self.editor_due)
            .saturating_duration_since(Instant::now())
    }

    fn tree_rss(&self) -> Option<u64> {
        let root = self.sys.process(self.root)?;
        // All current descendants, including WebView2 and Sidecars, without summing peers.
        let mut by_parent: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for process in self.sys.processes().values() {
            if let Some(parent) = process.parent().and_then(|pid| self.sys.process(pid)) {
                // A recycled PID might be newer than its supposed child.
                if process.pid() != parent.pid() && process.start_time() >= parent.start_time() {
                    by_parent
                        .entry(parent.pid())
                        .or_default()
                        .push(process.pid());
                }
            }
        }
        let mut rss = root.memory();
        let mut todo = by_parent.remove(&self.root).unwrap_or_default();
        while let Some(pid) = todo.pop() {
            if pid == self.root {
                continue;
            }
            rss = rss.saturating_add(self.sys.process(pid).map_or(0, |p| p.memory()));
            todo.extend(by_parent.remove(&pid).unwrap_or_default());
        }
        (rss != 0).then_some(rss)
    }
}
