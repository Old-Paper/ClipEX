// 职责：计算内存与避让迟滞以及闲时状态，不读取操作系统。
// 输入：设置、真实采样值与匹配的进程名。
// 输出：守护快照、降载世代及闲时预算所需的内存余量。
use crate::models::{AppSettings, GuardStatus, MemoryTier};

use super::{budget_bytes, idle::idle_ready, PRESSURE_ENTER_PERCENT, PRESSURE_EXIT_PERCENT};

const MIB: u64 = 1024 * 1024;

pub struct Monitor {
    status: GuardStatus,
    rss: Option<u64>,
    low_samples: u8,
    editor_misses: u8,
    idle: Option<u64>,
    cpu: Option<f32>,
}

impl Monitor {
    pub fn new(settings: &AppSettings) -> Self {
        let mut monitor = Self {
            status: GuardStatus::default(),
            rss: None,
            low_samples: 0,
            editor_misses: 0,
            idle: None,
            cpu: None,
        };
        monitor.reconfigure(settings);
        monitor
    }

    pub fn status(&self) -> &GuardStatus {
        &self.status
    }

    fn limit(&self) -> Option<u64> {
        budget_bytes(if self.status.editor_active {
            MemoryTier::OneGib
        } else {
            self.status.memory_tier
        })
    }

    pub fn memory_headroom(&self) -> Option<u64> {
        self.limit()
            .zip(self.rss)
            .map(|(limit, rss)| limit.saturating_sub(rss))
    }

    pub fn reconfigure(&mut self, settings: &AppSettings) {
        if settings.memory_tier != self.status.memory_tier {
            self.low_samples = 0;
        }
        self.status.memory_tier = settings.memory_tier;
        self.evaluate_memory(false);
        self.evaluate_idle(settings);
    }

    pub fn sample_editor(&mut self, name: Option<String>, settings: &AppSettings) {
        if let Some(name) = name {
            if !self.status.editor_active {
                self.status.editor_active = true;
                self.low_samples = 0;
                self.shed();
            }
            self.editor_misses = 0;
            self.status.active_editor_name = Some(name);
        } else if self.status.editor_active {
            self.editor_misses += 1;
            if self.editor_misses == 2 {
                self.status.editor_active = false;
                self.status.active_editor_name = None;
                self.low_samples = 0;
            }
        }
        self.reconfigure(settings);
    }

    pub fn sample_resources(
        &mut self,
        rss: Option<u64>,
        idle: Option<u64>,
        cpu: Option<f32>,
        settings: &AppSettings,
    ) {
        self.rss = rss;
        self.idle = idle;
        self.cpu = cpu.filter(|v| v.is_finite() && (0.0..=100.0).contains(v));
        self.status.tree_rss_mb = (rss.unwrap_or_default() / MIB).min(u32::MAX.into()) as u32;
        self.status.idle_secs = idle.unwrap_or_default();
        self.status.cpu_percent = self.cpu.unwrap_or_default();
        self.evaluate_memory(true);
        self.evaluate_idle(settings);
    }

    fn shed(&mut self) {
        self.status.shed_epoch = self.status.shed_epoch.saturating_add(1);
    }

    fn evaluate_memory(&mut self, count_sample: bool) {
        let limit = self.limit();
        self.status.effective_limit_mb = limit.map(|bytes| (bytes / MIB) as u32);
        match (limit, self.rss) {
            (None, _) => {
                self.status.memory_shedding = false;
                self.low_samples = 0;
            }
            (Some(limit), Some(rss)) if !self.status.memory_shedding => {
                // ceil(80%): the first whole byte meeting the threshold.
                if rss >= (limit * u64::from(PRESSURE_ENTER_PERCENT)).div_ceil(100) {
                    self.status.memory_shedding = true;
                    self.shed();
                }
            }
            (Some(limit), Some(rss)) if count_sample => {
                if rss < (limit * u64::from(PRESSURE_EXIT_PERCENT)).div_ceil(100) {
                    self.low_samples += 1;
                    if self.low_samples == 3 {
                        self.status.memory_shedding = false;
                        self.low_samples = 0;
                    }
                } else {
                    self.low_samples = 0;
                }
            }
            (_, None) => self.low_samples = 0,
            _ => {}
        }
    }

    fn evaluate_idle(&mut self, settings: &AppSettings) {
        self.status.background_paused = self.status.editor_active || self.status.memory_shedding;
        self.status.idle_ready = self.rss.is_some()
            && idle_ready(
                self.status.editor_active,
                self.status.memory_shedding,
                self.idle,
                self.cpu,
                settings.idle_secs,
            );
    }
}
