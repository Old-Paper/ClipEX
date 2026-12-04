// 职责：声明同步存储配置、脱敏响应及只写凭据请求。
// 输入：兼容配置 JSON 与 main 窗口的同步 IPC 请求。
// 输出：向后兼容的配置字段及 ts-rs 同步契约。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ExtraJson;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    #[default]
    Disabled,
    Backup,
    IdleBisync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Manual,
    Direct,
}

impl<'de> Deserialize<'de> for ProxyMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Input {
            #[serde(alias = "auto")]
            System,
            Manual,
            Direct,
        }
        Ok(match Input::deserialize(deserializer)? {
            Input::System => Self::System,
            Input::Manual => Self::Manual,
            Input::Direct => Self::Direct,
        })
    }
}

impl ProxyMode {
    // Rust source compatibility for the previous configuration model.
    #[allow(non_upper_case_globals)]
    pub const Auto: Self = Self::System;
}

pub const DEFAULT_IDLE_SECS: u32 = 300;
pub const DEFAULT_BACKUP_ROOT: &str = "ClipEX_Backup";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct SyncConfig {
    pub mode: SyncMode,
    pub remote_root: String,
    pub proxy_mode: ProxyMode,
    pub manual_proxy_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub library_id: Option<String>,
    pub backup_root_ids: Vec<String>,
    pub restore_dir: Option<String>,
    pub exchange_dir: Option<String>,
    pub exchange_pair_id: Option<String>,
    // STEP 08 compatibility. New writes use remote_root and manual_proxy_url.
    pub idle_secs: u32,
    pub backup_root_name: String,
    pub backup_folder_id: Option<String>,
    pub manual_proxy_port: Option<u16>,
    #[serde(flatten)]
    #[ts(skip)]
    pub extra: ExtraJson,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            mode: SyncMode::Disabled,
            remote_root: DEFAULT_BACKUP_ROOT.to_owned(),
            proxy_mode: ProxyMode::System,
            manual_proxy_url: None,
            oauth_client_id: None,
            library_id: None,
            backup_root_ids: Vec::new(),
            restore_dir: None,
            exchange_dir: None,
            exchange_pair_id: None,
            idle_secs: DEFAULT_IDLE_SECS,
            backup_root_name: DEFAULT_BACKUP_ROOT.to_owned(),
            backup_folder_id: None,
            manual_proxy_port: None,
            extra: ExtraJson::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct SyncConfigView {
    pub mode: SyncMode,
    pub remote_root: String,
    pub proxy_mode: ProxyMode,
    pub manual_proxy_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub has_client_secret: bool,
    pub library_id: String,
    pub backup_root_ids: Vec<String>,
    pub restore_dir: Option<String>,
    pub exchange_dir: Option<String>,
    pub exchange_pair_id: Option<String>,
}

/// Dedicated input, never returned; omitted secret preserves it; explicit empty clears it.
#[derive(Default, Deserialize, TS)]
#[serde(default)]
pub struct SyncConfigUpdate {
    pub mode: SyncMode,
    #[serde(default = "default_root")]
    pub remote_root: String,
    pub proxy_mode: ProxyMode,
    pub manual_proxy_url: Option<String>,
    pub oauth_client_id: Option<String>,
    #[ts(optional)]
    pub oauth_client_secret: Option<String>,
    pub library_id: Option<String>,
    pub backup_root_ids: Vec<String>,
    pub restore_dir: Option<String>,
    pub exchange_dir: Option<String>,
    pub exchange_pair_id: Option<String>,
}

fn default_root() -> String {
    DEFAULT_BACKUP_ROOT.to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncAction {
    Backup,
    Bisync,
    Restore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    #[default]
    Idle,
    Authorizing,
    Syncing,
    PausedByGuard,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncPhase {
    Authorize,
    Preflight,
    Refresh,
    PrepareRemote,
    PrepareRclone,
    DownloadMetadata,
    ExportMetadata,
    BackupMedia,
    RestoreMedia,
    BisyncMedia,
    UploadMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncProgressPhase {
    #[default]
    Preflight,
    DownloadSnapshot,
    ExportSnapshot,
    UploadSnapshot,
    SyncMedia,
    RestoreMedia,
    Bisync,
    Done,
}

/// Per-phase counters. Root indices are 1-based; zero means no root is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct SyncProgress {
    pub phase: SyncProgressPhase,
    pub percent: Option<u8>,
    #[ts(type = "number")]
    pub done_bytes: u64,
    #[ts(type = "number")]
    pub total_bytes: u64,
    #[ts(type = "number")]
    pub done_files: u64,
    #[ts(type = "number")]
    pub total_files: u64,
    pub root_index: u32,
    pub root_total: u32,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
pub struct SyncStatus {
    pub state: SyncState,
    pub connected: bool,
    pub account_email: Option<String>,
    pub rclone_available: bool,
    pub mode: SyncMode,
    #[ts(type = "number | null")]
    pub last_sync_at: Option<i64>,
    pub last_error: Option<super::IpcError>,
    pub last_error_phase: Option<SyncPhase>,
    pub current_phase: Option<SyncPhase>,
    pub progress: Option<SyncProgress>,
    // Process-local revision of folder orders committed by incoming sync.
    pub folder_order_revision: u32,
    pub conflict_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SyncConflictInfo {
    pub filename: String,
    #[ts(type = "number")]
    pub timestamp: i64,
    pub entity_type: String,
    pub asset_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BisyncState {
    Ready,
    NeedsInit,
    NeedsRecovery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BisyncReason {
    Ready,
    NotInitialized,
    ListingsIncomplete,
    Interrupted,
    UnsafeWorkspace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct BisyncHealth {
    pub state: BisyncState,
    pub reason: BisyncReason,
    pub confirmation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BisyncPreparation {
    Initialize,
    Recover,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SyncMediaConflict {
    pub id: String,
    pub relative_path: String,
    pub local_name: String,
    pub remote_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncMediaConflictChoice {
    KeepLocal,
    KeepRemote,
    KeepBoth,
}

#[derive(Debug, Default, Deserialize, TS)]
#[serde(default)]
pub struct SyncMediaConflictResolution {
    pub id: String,
    pub root_id: String,
    pub choice: Option<SyncMediaConflictChoice>,
}
