// 职责：协调只读双向同步健康和显式准备操作。
// 输入：当前同步配置、配对路径、私有状态和确认凭据。
// 输出：脱敏健康、拒绝过期确认或在独占传输租约内准备交换。
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{check_cancel, guard_paused, Slot, SyncEngine};
use crate::{
    cancel::CancelToken,
    models::{
        BisyncHealth, BisyncPreparation, BisyncReason, BisyncState, IpcError, SyncConfig, SyncPhase,
    },
    sync::{
        config::vault_error,
        proxy,
        rclone::{
            bisync::{Health, Scope},
            RcloneStorageProvider,
        },
        rclone_transfer::ExchangePair,
        transfer::provider_error,
        ProviderError,
    },
};

impl SyncEngine {
    pub fn bisync_health(&self) -> Result<BisyncHealth, IpcError> {
        #[cfg(all(windows, feature = "sync-smoke"))]
        if let Some(provider) = self.fixture_provider() {
            return self.bisync_health_with_provider(&provider?);
        }
        let config = self.settings.read().unwrap().sync.clone();
        let exchange = self.exchange(&config)?;
        let (folder, account) = self.local_binding(&config)?;
        let scope = self.local_scope(&exchange, &folder)?;
        self.health_view(&config, &scope, &account)
    }

    pub fn prepare_bisync(
        &self,
        action: BisyncPreparation,
        confirmation: String,
    ) -> Result<(), IpcError> {
        #[cfg(all(windows, feature = "sync-smoke"))]
        if self.fixture_remote.is_some() {
            return self.manual_bisync(Slot::Transfer, |cancel| {
                let provider = self
                    .fixture_provider()
                    .ok_or_else(|| provider_error(ProviderError::NotConfigured))??;
                self.prepare_using_provider(action, &confirmation, &provider, cancel)
            });
        }
        self.manual_bisync(Slot::Transfer, |cancel| {
            let (config, route) = {
                let settings = self.settings.read().unwrap();
                (settings.sync.clone(), proxy::effective(&settings))
            };
            let exchange = self.exchange(&config)?;
            let (folder, account) = self.local_binding(&config)?;
            let scope = self.local_scope(&exchange, &folder)?;
            let state =
                self.check_confirmation(&config, &scope, &account, action, &confirmation)?;
            if !RcloneStorageProvider::available(self.sidecar.as_deref()) {
                return Err(provider_error(ProviderError::RcloneMissing));
            }
            let proxy = proxy::resolve(&route).map_err(crate::sync::account::proxy_error)?;
            let provider = self
                .provider(&config, proxy, cancel)?
                .with_reporter(self.reporter());
            let (actual_folder, actual_account) = self.local_binding(&config)?;
            // A first resolution from an unbound, connected account is the only
            // permitted binding transition; the target must still be uninitialized.
            if actual_account != account || (!folder.is_empty() && actual_folder != folder) {
                return Err(provider_error(ProviderError::BisyncConfirmationStale));
            }
            let scope = exchange.scope(&self.data_dir, &provider)?;
            if folder.is_empty()
                && scope.state().map_err(provider_error)?.state != BisyncState::NeedsInit
            {
                return Err(provider_error(ProviderError::BisyncConfirmationStale));
            }
            self.run_preparation(&provider, &scope, state, cancel)
        })
    }

    pub(in crate::sync) fn with_conflict_lease<T>(
        &self,
        operation: impl FnOnce(&CancelToken) -> Result<T, IpcError>,
    ) -> Result<T, IpcError> {
        self.manual_bisync(Slot::Conflict, operation)
    }

    fn manual_bisync<T>(
        &self,
        slot: Slot,
        operation: impl FnOnce(&CancelToken) -> Result<T, IpcError>,
    ) -> Result<T, IpcError> {
        // Acquire the same cancel token before guard admission so busy always wins.
        let cancel = CancelToken::new();
        let lease = self.reserve(slot, cancel.clone())?;
        let result = (|| {
            let _work = self
                .guard
                .begin_sync_work(cancel.clone())
                .map_err(|_| guard_paused())?;
            check_cancel(&cancel)?;
            operation(&cancel)
        })();
        lease.finish(result.map_err(|error| {
            if error.code == "io_error" {
                provider_error(ProviderError::Configuration)
            } else {
                error
            }
        }))
    }

    #[cfg(any(test, feature = "sync-smoke"))]
    pub(in crate::sync) fn bisync_health_with_provider(
        &self,
        provider: &RcloneStorageProvider,
    ) -> Result<BisyncHealth, IpcError> {
        let config = self.settings.read().unwrap().sync.clone();
        let scope = self.exchange(&config)?.scope(&self.data_dir, provider)?;
        self.health_view(&config, &scope, "offline-fixture")
    }

    #[cfg(test)]
    pub(in crate::sync) fn prepare_bisync_with_provider(
        &self,
        action: BisyncPreparation,
        confirmation: String,
        provider: &RcloneStorageProvider,
    ) -> Result<(), IpcError> {
        self.manual_bisync(Slot::Transfer, |cancel| {
            self.prepare_using_provider(action, &confirmation, provider, cancel)
        })
    }

    #[cfg(any(test, feature = "sync-smoke"))]
    fn prepare_using_provider(
        &self,
        action: BisyncPreparation,
        confirmation: &str,
        provider: &RcloneStorageProvider,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        let config = self.settings.read().unwrap().sync.clone();
        let scope = self.exchange(&config)?.scope(&self.data_dir, provider)?;
        let state =
            self.check_confirmation(&config, &scope, "offline-fixture", action, confirmation)?;
        self.run_preparation(provider, &scope, state, cancel)
    }

    fn run_preparation(
        &self,
        provider: &RcloneStorageProvider,
        scope: &Scope,
        state: Health,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        self.phase(SyncPhase::BisyncMedia);
        provider
            .prepare_bisync_scope(scope, state.state, &state.fingerprint, cancel)
            .map_err(provider_error)
    }

    fn health_view(
        &self,
        config: &SyncConfig,
        scope: &Scope,
        account: &str,
    ) -> Result<BisyncHealth, IpcError> {
        let state = scope.state().map_err(provider_error)?;
        Ok(BisyncHealth {
            state: state.state,
            reason: state.reason,
            confirmation: self.confirmation(config, scope, account, &state)?,
        })
    }

    fn check_confirmation(
        &self,
        config: &SyncConfig,
        scope: &Scope,
        account: &str,
        action: BisyncPreparation,
        confirmation: &str,
    ) -> Result<Health, IpcError> {
        let state = scope.state().map_err(provider_error)?;
        let expected = match action {
            BisyncPreparation::Initialize => BisyncState::NeedsInit,
            BisyncPreparation::Recover => BisyncState::NeedsRecovery,
        };
        if state.state != expected
            || self
                .confirmation(config, scope, account, &state)?
                .as_deref()
                != Some(confirmation)
        {
            return Err(provider_error(ProviderError::BisyncConfirmationStale));
        }
        Ok(state)
    }

    fn confirmation(
        &self,
        config: &SyncConfig,
        scope: &Scope,
        account: &str,
        state: &Health,
    ) -> Result<Option<String>, IpcError> {
        if matches!(
            state.reason,
            BisyncReason::Ready | BisyncReason::UnsafeWorkspace
        ) {
            return Ok(None);
        }
        let mut digest = Sha256::new();
        digest.update(self.bisync_nonce.as_bytes());
        digest.update(
            serde_json::to_vec(config).map_err(|_| provider_error(ProviderError::Configuration))?,
        );
        digest.update(format!("\0{account}\0{scope:?}\0{state:?}"));
        Ok(Some(format!("{:x}", digest.finalize())))
    }

    fn local_binding(&self, config: &SyncConfig) -> Result<(String, String), IpcError> {
        let record = self.vault.load().map_err(vault_error)?.unwrap_or_default();
        let token = record
            .tokens
            .filter(|token| Some(token.client_id.as_str()) == config.oauth_client_id.as_deref())
            .ok_or_else(|| provider_error(ProviderError::NotConfigured))?;
        let folder = record
            .root_folder_id
            .filter(|_| record.root_name.as_deref() == Some(config.remote_root.as_str()))
            .unwrap_or_default();
        Ok((folder, token.subject))
    }

    fn local_scope(&self, exchange: &Exchange, folder: &str) -> Result<Scope, IpcError> {
        Scope::new(
            &self.data_dir,
            &self.private.join("rclone"),
            folder,
            &exchange.library,
            &exchange.pair,
            &exchange.mounted,
        )
        .map_err(provider_error)
    }

    pub(in crate::sync) fn exchange_pair(
        &self,
        config: &SyncConfig,
    ) -> Result<ExchangePair, IpcError> {
        let (Some(path), Some(id)) = (&config.exchange_dir, &config.exchange_pair_id) else {
            return Err(IpcError::new(
                "exchange_path_required",
                "请先选定专用交换目录与 pair ID。",
            ));
        };
        Ok(ExchangePair {
            directory: PathBuf::from(path),
            id: id.clone(),
        })
    }

    fn exchange(&self, config: &SyncConfig) -> Result<Exchange, IpcError> {
        let pair = self.exchange_pair(config)?;
        let mounted = self
            .db
            .mounted_roots()?
            .into_iter()
            .map(|root| root.display_path.into())
            .collect();
        Ok(Exchange {
            library: self.library_id(config).to_owned(),
            pair,
            mounted,
        })
    }
}

struct Exchange {
    library: String,
    pair: ExchangePair,
    mounted: Vec<PathBuf>,
}

impl Exchange {
    fn scope(&self, app_data: &Path, provider: &RcloneStorageProvider) -> Result<Scope, IpcError> {
        provider
            .bisync_scope(app_data, &self.library, &self.pair, &self.mounted)
            .map_err(provider_error)
    }
}
