// 职责：聚合同步配置、授权、元数据合并与 Rclone 调度。
// 输入：本地库、同步设置、授权信息和取消信号。
// 输出：独立的后端模块与存储适配器契约。
mod account;
pub(crate) mod config;
pub(crate) mod conflict_media;
mod drive;
pub mod engine;
pub(crate) mod folder_order_payload;
pub mod merge;
pub mod oauth;
#[cfg(all(windows, any(test, debug_assertions)))]
mod offline;
mod progress;
pub mod provider;
pub use crate::network_proxy as proxy;
pub mod rclone;
mod rclone_crypto;
mod rclone_diagnostics;
mod rclone_paths;
#[doc(hidden)]
pub mod rclone_relay;
pub mod rclone_transfer;
mod remote_guard;
mod snapshots;
#[cfg(all(windows, feature = "sync-smoke"))]
pub(crate) mod stage_b_fixture;
mod transfer;
pub mod vault;

pub use provider::{NullProvider, ProviderError, RemoteObject, StorageProvider};

fn now_ms() -> i64 {
    let duration = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}
