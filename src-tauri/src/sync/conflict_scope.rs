// 职责：绑定媒体冲突与当前双向交换的配置和本地日志。
// 输入：交换对、本机挂载根、已绑定远端命名空间。
// 输出：经过路径与身份校验的冲突视图。
use super::{hex_id, journal, scope};
use crate::sync::{
    engine::SyncEngine, rclone_paths as paths, rclone_transfer::ExchangePair,
    transfer::provider_error, ProviderError,
};
use crate::{
    db::MediaRoot,
    models::{IpcError, SyncMediaConflict},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Exchange {
    pub(super) library: String,
    pub(super) pair: ExchangePair,
    pub(super) mounted: Vec<PathBuf>,
    pub(super) roots: Vec<MediaRoot>,
}

impl SyncEngine {
    pub(super) fn conflict_exchange(&self) -> Result<Option<Exchange>, IpcError> {
        let config = self.settings.read().unwrap().sync.clone();
        let (Some(directory), Some(id)) = (&config.exchange_dir, &config.exchange_pair_id) else {
            return Ok(None);
        };
        let library = self.library_id(&config).to_owned();
        paths::uuid(&library)
            .and_then(|_| paths::uuid(id))
            .map_err(provider_error)?;
        let roots = self.db.mounted_roots()?;
        let mounted = roots
            .iter()
            .map(|root| PathBuf::from(&root.display_path))
            .collect::<Vec<_>>();
        let directory = paths::separate_directory(Path::new(directory), &self.data_dir, &mounted)
            .map_err(provider_error)?;
        Ok(Some(Exchange {
            library,
            pair: ExchangePair {
                id: id.clone(),
                directory,
            },
            mounted,
            roots,
        }))
    }

    pub fn media_conflicts(&self) -> Result<Vec<SyncMediaConflict>, IpcError> {
        let Some(exchange) = self.conflict_exchange()? else {
            return Ok(Vec::new());
        };
        #[cfg(all(windows, feature = "sync-smoke"))]
        if self.fixture_remote.is_some() {
            return self.list_conflict_namespace(&exchange, "");
        }
        let config = self.settings.read().unwrap().sync.clone();
        let vault = self
            .vault
            .load()
            .map_err(crate::sync::config::vault_error)?
            .unwrap_or_default();
        let Some(namespace) = vault.root_folder_id.filter(|_| {
            vault.root_name.as_deref() == Some(config.remote_root.as_str())
                && vault.tokens.is_some_and(|tokens| {
                    Some(tokens.client_id.as_str()) == config.oauth_client_id.as_deref()
                })
        }) else {
            return Ok(Vec::new());
        };
        self.list_conflict_namespace(&exchange, &namespace)
    }

    pub(super) fn list_conflict_namespace(
        &self,
        exchange: &Exchange,
        namespace: &str,
    ) -> Result<Vec<SyncMediaConflict>, IpcError> {
        let scope = scope(
            &exchange.library,
            &exchange.pair.id,
            &exchange.pair.directory,
            namespace,
        )
        .map_err(provider_error)?;
        let directory = self
            .private
            .join("rclone")
            .join("media-conflicts")
            .join(&scope);
        let Some(store) = journal::Store::existing(&directory, &scope).map_err(provider_error)?
        else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for entry in fs::read_dir(&store.dir)
            .map_err(ProviderError::from)
            .map_err(provider_error)?
        {
            let entry = entry.map_err(ProviderError::from).map_err(provider_error)?;
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".conflict"))
                .filter(|id| hex_id(id))
            else {
                continue;
            };
            if let Some(conflict) = store.conflict(id).map_err(provider_error)? {
                result.push(conflict.view(&scope));
            }
        }
        result.sort_unstable_by(|a, b| a.relative_path.cmp(&b.relative_path));
        Ok(result)
    }
}
