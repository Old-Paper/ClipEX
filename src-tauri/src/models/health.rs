// 职责：声明健康检查返回契约。
// 输入：应用版本、SQLite 状态与 WebView 内存档位。
// 输出：health_check 使用的 Rust DTO 与对应的 ts-rs 类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::MemoryTier;

/// `health_check` 冒烟命令的返回值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct HealthStatus {
    pub app_version: String,
    pub sqlite_version: String,
    pub user_version: u32,
    pub journal_mode: String,
    pub wal_enabled: bool,
    pub foreign_keys: bool,
    pub memory_tier: MemoryTier,
}
