// 职责：让 Windows 调试回归调用生产同步流程而不接触网络。
// 输入：隔离的本地 Rclone 别名、测试设置与取消令牌。
// 输出：生产方案 B 传输或同库已提交快照的应用结果。
use crate::{
    cancel::CancelToken,
    identity::validate_uuid,
    models::{IpcError, SyncAction},
};

use super::{
    engine::SyncEngine, rclone::RcloneStorageProvider, snapshots, transfer::provider_error,
};

impl SyncEngine {
    #[doc(hidden)]
    pub fn run_with_provider(
        &self,
        action: SyncAction,
        provider: &RcloneStorageProvider,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        let config = self.settings.read().unwrap().sync.clone();
        self.transfer_with_provider(action, &config, || Ok(provider), cancel)
    }

    #[doc(hidden)]
    pub fn pull_metadata_with_provider(
        &self,
        provider: &RcloneStorageProvider,
        cancel: &CancelToken,
    ) -> Result<bool, IpcError> {
        let config = self.settings.read().unwrap().sync.clone();
        let library = self.library_id(&config);
        validate_uuid(library)?;
        let bindings = provider
            .mirror_bindings(library, cancel)
            .map_err(provider_error)?;
        snapshots::download(self, provider, library, &bindings, cancel)
    }
}
