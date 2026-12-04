// 职责：约定远端存储适配器的四项能力：列出、读取流、上传、取消。
// 输入：Rust 主进程构造的对象键、本地源文件路径与取消令牌。
// 输出：StorageProvider Trait 与未配置占位实现；不含 Rclone 调用、调度或合并逻辑。
use std::io::Read;
use std::path::Path;

use thiserror::Error;

use crate::cancel::CancelToken;

/// 远端对象摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteObject {
    pub key: String,
    pub size_bytes: u64,
    pub modified_ms: Option<i64>,
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("storage provider not configured")]
    NotConfigured,
    #[error("operation cancelled")]
    Cancelled,
    #[error("rclone_missing")]
    RcloneMissing,
    #[error("invalid sync path or object key")]
    InvalidPath,
    #[error("a selected backup root is unavailable")]
    BackupRootUnavailable,
    #[error("mirror namespace conflicts with an existing remote object")]
    MirrorConflict,
    #[error("storage integrity check failed")]
    Integrity,
    #[error("bisync requires a reviewed initial state or recovery")]
    BisyncReview,
    #[error("bisync requires explicit initialization")]
    BisyncNeedsInit,
    #[error("bisync requires explicit recovery")]
    BisyncNeedsRecovery,
    #[error("bisync health or scope changed")]
    BisyncConfirmationStale,
    #[error("bisync preparation could not safely unify both sides")]
    BisyncPreparationBlocked,
    #[error("storage configuration could not be opened")]
    Configuration,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("rclone process could not be started")]
    RcloneStartFailed,
    #[error("rclone process status unavailable")]
    RcloneWaitFailed,
    #[error("rclone command output could not be processed")]
    RcloneOutputFailed,
    #[error("rclone returned a nonzero exit status")]
    RcloneExit(i32),
    #[error("rclone source or destination directory not found")]
    RcloneDirectoryMissing,
}

/// 远端存储适配器（初期唯一实现为 Rclone，阶段 3 接入）。
pub trait StorageProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn list_objects(
        &self,
        prefix: &str,
        cancel: &CancelToken,
    ) -> Result<Vec<RemoteObject>, ProviderError>;
    fn read_object(
        &self,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError>;
    /// Bound remote download staging before returning a reader whenever the adapter spools data.
    fn read_object_bounded(
        &self,
        key: &str,
        _max_bytes: u64,
        cancel: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError> {
        self.read_object(key, cancel)
    }
    fn upload_object(
        &self,
        local: &Path,
        key: &str,
        cancel: &CancelToken,
    ) -> Result<RemoteObject, ProviderError>;
    /// 取消本适配器所有在途任务（例如关闭对应 Job 的最后句柄）。
    fn cancel(&self);
}

/// 未授权时的占位实现：所有操作返回 NotConfigured。
#[derive(Debug, Default)]
pub struct NullProvider;

impl StorageProvider for NullProvider {
    fn name(&self) -> &'static str {
        "null"
    }
    fn list_objects(
        &self,
        _prefix: &str,
        _cancel: &CancelToken,
    ) -> Result<Vec<RemoteObject>, ProviderError> {
        Err(ProviderError::NotConfigured)
    }
    fn read_object(
        &self,
        _key: &str,
        _cancel: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError> {
        Err(ProviderError::NotConfigured)
    }
    fn upload_object(
        &self,
        _local: &Path,
        _key: &str,
        _cancel: &CancelToken,
    ) -> Result<RemoteObject, ProviderError> {
        Err(ProviderError::NotConfigured)
    }
    fn cancel(&self) {}
}
