// 职责：实现备份、恢复和闲时双向传输的阶段顺序和守护边界。
// 输入：经过单飞与守护检查的同步动作、配置及取消令牌。
// 输出：已发布快照、受限媒体传输或无敏感内容的结构化错误。
use std::path::{Path, PathBuf};

use crate::{
    cancel::CancelToken,
    identity::validate_uuid,
    models::{IpcError, SyncAction, SyncPhase},
};

use super::{
    account::{oauth_error, proxy_error},
    config::vault_error,
    drive::{self, DriveStep},
    engine::{check_cancel, SyncEngine},
    oauth::{self, OAuthError},
    proxy::{self, ResolvedProxy},
    rclone::{mirror_roots, RcloneStorageProvider},
    remote_guard,
    snapshots::{self, Snapshot},
    ProviderError,
};

pub(super) fn provider_error(error: ProviderError) -> IpcError {
    let (code, message) = match error {
        ProviderError::RcloneMissing => (
            "rclone_missing",
            "未找到 rclone.exe，请安装 Sidecar 或配置系统 PATH。",
        ),
        ProviderError::Cancelled => ("sync_cancelled", "同步已取消。"),
        ProviderError::InvalidPath => (
            "sync_invalid_path",
            "同步目录、媒体类型或对象路径不符合安全限制。",
        ),
        ProviderError::BackupRootUnavailable => (
            "backup_root_unavailable",
            "所选挂载根已脱机、失效或不可读；未启动该次镜像同步。",
        ),
        ProviderError::MirrorConflict => (
            "backup_mirror_conflict",
            "云端已有同名或重复目录，无法确认镜像归属；请检查备份目录。",
        ),
        ProviderError::Integrity => ("sync_integrity", "同步数据校验失败，未覆盖本地文件。"),
        ProviderError::BisyncReview => ("bisync_review_required", "双向同步工作区无法安全处理。"),
        ProviderError::BisyncNeedsInit => ("needs_init", "请先确认并初始化双向同步。"),
        ProviderError::BisyncNeedsRecovery => {
            ("needs_recovery", "双向同步工作状态需要检查并恢复。")
        }
        ProviderError::BisyncConfirmationStale => (
            "bisync_confirmation_stale",
            "交换配置或工作状态已变更，请刷新并重新确认。",
        ),
        ProviderError::BisyncPreparationBlocked => (
            "bisync_preparation_collision",
            "无法安全准备双向同步。请核对两侧同名文件和交换目录后重试。",
        ),
        ProviderError::NotConfigured => ("sync_not_connected", "请先连接 Google 账户。"),
        ProviderError::Configuration => {
            ("rclone_config_failed", "无法准备或保存 Rclone 临时配置。")
        }
        ProviderError::RcloneStartFailed => ("rclone_start_failed", "无法启动 Rclone 进程。"),
        ProviderError::RcloneWaitFailed => ("rclone_wait_failed", "无法获取 Rclone 退出状态。"),
        ProviderError::RcloneOutputFailed => ("rclone_output_failed", "无法处理 Rclone 输出。"),
        ProviderError::RcloneExit(status) => return super::rclone_diagnostics::exit_error(status),
        ProviderError::RcloneDirectoryMissing => return super::rclone_diagnostics::exit_error(3),
        ProviderError::Io(_) => (
            "sync_local_io",
            "无法读取或写入本地同步数据，请检查权限与磁盘空间。",
        ),
    };
    IpcError::new(code, message)
}

impl SyncEngine {
    pub(super) fn run_action(
        &self,
        action: SyncAction,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        check_cancel(cancel)?;
        let (config, route) = {
            let settings = self.settings.read().unwrap();
            (settings.sync.clone(), proxy::effective(&settings))
        };
        self.transfer_with_provider(
            action,
            &config,
            || {
                if !RcloneStorageProvider::available(self.sidecar.as_deref()) {
                    return Err(provider_error(ProviderError::RcloneMissing));
                }
                let proxy = proxy::resolve(&route).map_err(proxy_error)?;
                Ok(self
                    .provider(&config, proxy, cancel)?
                    .with_reporter(self.reporter()))
            },
            cancel,
        )
    }

    pub(super) fn transfer_with_provider<P: std::borrow::Borrow<RcloneStorageProvider>>(
        &self,
        action: SyncAction,
        config: &crate::models::SyncConfig,
        provider: impl FnOnce() -> Result<P, IpcError>,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        check_cancel(cancel)?;
        let library = self.library_id(config);
        validate_uuid(library)?;
        let roots = self.db.mounted_roots()?;
        let mirror_roots = if action == SyncAction::Backup {
            if config.backup_root_ids.is_empty()
                || !config
                    .backup_root_ids
                    .iter()
                    .any(|id| roots.iter().any(|root| &root.root_id == id))
            {
                return Err(IpcError::new(
                    "backup_roots_required",
                    "请至少勾选一个已挂载的备份目录。",
                ));
            }
            mirror_roots::preflight(&roots, &config.backup_root_ids, &self.data_dir, cancel)
                .map_err(provider_error)?
        } else {
            Vec::new()
        };
        let mounted: Vec<PathBuf> = roots
            .iter()
            .map(|root| PathBuf::from(&root.display_path))
            .collect();
        let restore = (action == SyncAction::Restore)
            .then(|| self.restore_destination(config, &mounted))
            .transpose()?;
        let pair = (action == SyncAction::Bisync)
            .then(|| self.exchange_pair(config))
            .transpose()?;
        let provider = provider()?;
        let provider = provider.borrow();
        if let Some(pair) = &pair {
            provider
                .bisync_workdir(&self.data_dir, library, pair, &mounted)
                .map_err(provider_error)?;
        }
        check_cancel(cancel)?;
        let mut bindings = std::collections::BTreeMap::new();
        let has_snapshot = if action == SyncAction::Backup {
            false
        } else {
            self.phase(SyncPhase::DownloadMetadata);
            bindings = provider
                .mirror_bindings(library, cancel)
                .map_err(provider_error)?;
            snapshots::download(self, provider, library, &bindings, cancel)?
        };
        if action == SyncAction::Restore {
            self.phase(SyncPhase::RestoreMedia);
            let has_mirror = provider
                .restore_mirrors(&self.data_dir, library, restore.unwrap(), &mounted, cancel)
                .map_err(provider_error)?;
            if !has_snapshot && !has_mirror {
                return Err(IpcError::new(
                    "remote_backup_empty",
                    "当前库在云端还没有可恢复的备份。",
                ));
            }
            return check_cancel(cancel);
        }
        match action {
            SyncAction::Backup => {
                self.phase(SyncPhase::BackupMedia);
                bindings = provider
                    .backup_mirrors(library, &mirror_roots, cancel)
                    .map_err(provider_error)?;
            }
            SyncAction::Bisync => {
                self.phase(SyncPhase::BisyncMedia);
                provider
                    .bisync(&self.data_dir, library, &pair.unwrap(), &mounted, cancel)
                    .map_err(provider_error)?;
            }
            SyncAction::Restore => unreachable!(),
        }
        bindings.retain(|root, _| {
            config.backup_root_ids.contains(root)
                && roots.iter().any(|mounted| &mounted.root_id == root)
        });
        check_cancel(cancel)?;
        self.phase(SyncPhase::ExportMetadata);
        let snapshot = Snapshot::export(self, library, &bindings)?;
        self.phase(SyncPhase::UploadMetadata);
        snapshot.upload(provider, cancel)
    }

    fn restore_destination<'a>(
        &self,
        config: &'a crate::models::SyncConfig,
        mounted: &[PathBuf],
    ) -> Result<&'a Path, IpcError> {
        let path = Path::new(
            config
                .restore_dir
                .as_deref()
                .ok_or_else(|| IpcError::new("restore_path_required", "请先选定独立恢复目录。"))?,
        );
        super::rclone_paths::separate_directory(path, &self.data_dir, mounted)
            .map_err(provider_error)?;
        Ok(path)
    }

    pub(super) fn provider(
        &self,
        config: &crate::models::SyncConfig,
        proxy: ResolvedProxy,
        cancel: &CancelToken,
    ) -> Result<RcloneStorageProvider, IpcError> {
        #[cfg(all(windows, feature = "sync-smoke"))]
        if let Some(provider) = self.fixture_provider() {
            return provider;
        }
        self.phase(SyncPhase::Refresh);
        let account = self.account_lock.lock().unwrap();
        let mut data = self.vault.load().map_err(vault_error)?.unwrap_or_default();
        let tokens = data
            .tokens
            .as_mut()
            .filter(|tokens| Some(tokens.client_id.as_str()) == config.oauth_client_id.as_deref())
            .ok_or_else(|| provider_error(ProviderError::NotConfigured))?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let refresh = rt.block_on(oauth::refresh_access_token_if_needed(
            tokens, &proxy, cancel,
        ));
        if let Err(error) = refresh {
            if error == OAuthError::ReauthorizationRequired {
                self.set_account(None);
            }
            return Err(if error == OAuthError::Cancelled {
                provider_error(ProviderError::Cancelled)
            } else {
                oauth_error(error)
            });
        }
        // Commit any refreshed token before lookup: a later Drive error must not drop a rotated token.
        self.vault.save(&data).map_err(vault_error)?;
        self.phase(SyncPhase::PrepareRemote);
        let root = if data.root_name.as_deref() == Some(config.remote_root.as_str()) {
            data.root_folder_id.clone()
        } else {
            None
        };
        let token = &data.tokens.as_ref().unwrap().access_token;
        let client = drive::client(&proxy).map_err(|error| error.ipc(DriveStep::Inspect))?;
        let prepared = rt.block_on(async {
            let used_saved_id = root.is_some();
            let folder = match root {
                Some(id) => id,
                None => drive::resolve_folder(&client, &config.remote_root, token, cancel).await?,
            };
            remote_guard::verify(&client, drive::FILES, &folder, used_saved_id, token, cancel)
                .await?;
            Ok::<_, IpcError>(folder)
        });
        if prepared
            .as_ref()
            .is_err_and(|error| error.code == "oauth_reauthorize")
        {
            self.set_account(None);
        }
        let folder = prepared?;
        if data.root_folder_id.as_deref() != Some(folder.as_str())
            || data.root_name.as_deref() != Some(config.remote_root.as_str())
        {
            data.root_folder_id = Some(folder.clone());
            data.root_name = Some(config.remote_root.clone());
            self.vault.save(&data).map_err(vault_error)?;
        }
        drop(account);
        check_cancel(cancel)?;
        self.phase(SyncPhase::PrepareRclone);
        RcloneStorageProvider::discover(
            self.sidecar.as_deref(),
            &self.private,
            self.vault.clone(),
            self.account_lock.clone(),
            proxy,
            &folder,
        )
        .map_err(provider_error)
    }
}
