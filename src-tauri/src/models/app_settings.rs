// 职责：声明和初始化应用级设置。
// 输入：持久化设置 JSON，或首次启动时的默认值。
// 输出：应用设置及其由 ts-rs 导出的类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ExtraJson, MemoryTier, NetworkProxyConfig, SyncConfig, DEFAULT_IDLE_SECS};

/// 应用设置。缺失字段取兼容默认值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct AppSettings {
    pub memory_tier: MemoryTier,
    pub blacklist_processes: Vec<String>,
    #[ts(type = "number")]
    pub idle_secs: u64,
    pub close_to_tray: bool,
    pub onboarding_completed: bool,
    pub ignore_sidecar_files: bool,
    // 旧配置保留字段；迁移时并入 blacklist_processes。
    pub extra_editor_processes: Vec<String>,
    pub sync: SyncConfig,
    pub network_proxy: Option<NetworkProxyConfig>,
    #[serde(flatten)]
    #[ts(skip)]
    pub extra: ExtraJson,
}

/// Explicit onboarding choices. Omit the entire IPC argument to keep current settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct OnboardingPreferences {
    pub close_to_tray: bool,
    pub ignore_sidecar_files: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            memory_tier: MemoryTier::default(),
            blacklist_processes: crate::guard::BUILTIN_EDITOR_PROCESSES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            idle_secs: u64::from(DEFAULT_IDLE_SECS),
            close_to_tray: true,
            onboarding_completed: false,
            ignore_sidecar_files: true,
            extra_editor_processes: Vec::new(),
            sync: SyncConfig::default(),
            network_proxy: None,
            extra: ExtraJson::new(),
        }
    }
}
