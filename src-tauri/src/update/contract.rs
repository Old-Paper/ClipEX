// 职责：声明应用版本检查的 IPC 结果与本地设置视图。
// 输入：已筛选的 GitHub 发布和当前生效的应用配置。
// 输出：由 serde 和 ts-rs 共享的只读更新数据。
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
pub struct UpdateSettingsView {
    pub current_version: String,
    pub auto_check_updates: bool,
    pub include_prerelease_updates: bool,
    pub ignored_update_version: Option<String>,
    #[ts(type = "number | null")]
    pub last_update_check_ts: Option<i64>,
    pub checks_available: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
pub struct UpdateRelease {
    pub version: String,
    pub url: String,
    pub summary: String,
    pub prerelease: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckResult {
    Skipped,
    Failed {
        message: Option<String>,
    },
    UpToDate {
        settings: UpdateSettingsView,
    },
    Available {
        settings: UpdateSettingsView,
        release: UpdateRelease,
        ignored: bool,
    },
}
