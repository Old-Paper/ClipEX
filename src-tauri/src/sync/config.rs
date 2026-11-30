// 职责：校验同步配置，串行更新普通设置与 DPAPI 凭据，并提供脱敏视图。
// 输入：同步 IPC 请求、已挂载根和 `config.json` 当前内容。
// 输出：原子配置替换与不包含任何密钥或令牌的配置响应。
use std::{collections::HashSet, path::Path};

use zeroize::Zeroizing;

use crate::{
    cancel::CancelToken,
    identity::validate_uuid,
    models::{
        AppSettings, IpcError, ProxyMode, SyncConfig, SyncConfigUpdate, SyncConfigView,
        DEFAULT_BACKUP_ROOT,
    },
};

use super::{
    engine::{Slot, SyncEngine},
    oauth::{validate_client_id, validate_client_secret},
    proxy::canonical_manual,
    vault::VaultData,
};

pub(super) fn vault_error(_: super::vault::VaultError) -> IpcError {
    IpcError::new(
        "vault_unavailable",
        "无法读取或更新 Windows 同步凭据。可断开账户后重新配置。",
    )
}

fn invalid() -> IpcError {
    IpcError::new(
        "invalid_sync_config",
        "同步配置中的目录、标识或 OAuth 客户端信息无效。",
    )
}

fn root_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value.trim() == value
        && !matches!(value, "." | "..")
        && !value
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

fn make_absolute(value: &Option<String>) -> bool {
    value.as_ref().is_none_or(|value| {
        value.len() <= 4096
            && !value.chars().any(char::is_control)
            && Path::new(value).is_absolute()
    })
}

pub(crate) fn normalize_loaded(config: &mut SyncConfig) {
    if config.remote_root == DEFAULT_BACKUP_ROOT && root_name(&config.backup_root_name) {
        config.remote_root = config.backup_root_name.clone();
    }
    if config.manual_proxy_url.is_none() && config.proxy_mode == ProxyMode::Manual {
        config.manual_proxy_url = config
            .manual_proxy_port
            .filter(|p| *p != 0)
            .map(|p| format!("http://127.0.0.1:{p}"));
    }
    config.manual_proxy_url = config
        .manual_proxy_url
        .as_deref()
        .and_then(|raw| canonical_manual(raw).ok());
    config.backup_root_name = config.remote_root.clone();
    config.backup_folder_id = None; // no trust in unbound IDs from pre-OAuth config
    config.manual_proxy_port = None;
    // These keys were never supported in config.json. Do not persist accidental plaintext.
    config.extra.retain(|key, _| !sensitive_key(key));
}

pub(crate) fn sensitive_key(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        key.as_str(),
        "oauthclientsecret" | "clientsecret" | "accesstoken" | "refreshtoken" | "token"
    )
}

pub(crate) fn settings_view(mut settings: AppSettings) -> AppSettings {
    settings.extra.clear();
    settings.sync.extra.clear();
    normalize_loaded(&mut settings.sync);
    let mut proxy = crate::network_proxy::effective(&settings);
    proxy.extra.clear();
    proxy.manual_url = proxy
        .manual_url
        .as_deref()
        .and_then(|url| canonical_manual(url).ok());
    settings.network_proxy = Some(proxy);
    settings
}

impl SyncEngine {
    fn view(&self, config: &SyncConfig, vault: &VaultData) -> SyncConfigView {
        SyncConfigView {
            mode: config.mode,
            remote_root: config.remote_root.clone(),
            proxy_mode: config.proxy_mode,
            manual_proxy_url: config
                .manual_proxy_url
                .as_deref()
                .and_then(|raw| canonical_manual(raw).ok()),
            oauth_client_id: config.oauth_client_id.clone(),
            has_client_secret: vault.client_secret.is_some(),
            library_id: self.library_id(config).to_owned(),
            backup_root_ids: config.backup_root_ids.clone(),
            restore_dir: config.restore_dir.clone(),
            exchange_dir: config.exchange_dir.clone(),
            exchange_pair_id: config.exchange_pair_id.clone(),
        }
    }

    pub(super) fn library_id<'a>(&'a self, config: &'a SyncConfig) -> &'a str {
        config.library_id.as_deref().unwrap_or(&self.device_id)
    }

    pub fn config(&self) -> Result<SyncConfigView, IpcError> {
        // The provider can hold account_lock during lengthy operations. The vault is
        // atomic; settings lock alone serializes this snapshot with config changes.
        let settings = self.settings.read().unwrap();
        let record = self.vault.load().map_err(vault_error)?.unwrap_or_default();
        Ok(self.view(&settings.sync, &record))
    }

    pub fn update_config(&self, request: SyncConfigUpdate) -> Result<SyncConfigView, IpcError> {
        let lease = self.reserve(Slot::Configure, CancelToken::new())?;
        lease.finish(self.write_config(request))
    }

    fn write_config(&self, mut request: SyncConfigUpdate) -> Result<SyncConfigView, IpcError> {
        let secret = request.oauth_client_secret.take().map(Zeroizing::new);
        let roots = self.db.list_roots()?;
        let mut seen = HashSet::new();
        if !root_name(&request.remote_root)
            || request
                .oauth_client_id
                .as_deref()
                .is_some_and(|id| !validate_client_id(id))
            || secret
                .as_ref()
                .is_some_and(|s| !s.is_empty() && !validate_client_secret(s))
            || !make_absolute(&request.restore_dir)
            || !make_absolute(&request.exchange_dir)
            || request
                .backup_root_ids
                .iter()
                .any(|id| !roots.iter().any(|root| root.root_id == *id) || !seen.insert(id))
            || [&request.library_id, &request.exchange_pair_id]
                .into_iter()
                .flatten()
                .any(|id| validate_uuid(id).is_err())
            || request.exchange_dir.is_some() != request.exchange_pair_id.is_some()
        {
            return Err(invalid());
        }
        let mut settings = self.settings.write().unwrap();
        // Older callers may still set the initial route, but cannot override an
        // explicitly saved global setting.
        let (proxy_mode, url) = if settings.network_proxy.is_some() {
            (
                settings.sync.proxy_mode,
                settings.sync.manual_proxy_url.clone(),
            )
        } else {
            let mut proxy = crate::models::NetworkProxyConfig {
                mode: request.proxy_mode,
                manual_url: request.manual_proxy_url.take(),
                ..Default::default()
            };
            if settings.sync.proxy_mode != proxy.mode
                || settings.sync.manual_proxy_url != proxy.manual_url
            {
                crate::network_proxy::normalize_update(&mut proxy)?;
            }
            (proxy.mode, proxy.manual_url)
        };
        let _account = self.account_lock.lock().unwrap();
        let old_vault = self.vault.load().map_err(vault_error)?;
        let mut vault = old_vault.clone().unwrap_or_default();
        let old = &settings.sync;
        let changed_client = old.oauth_client_id != request.oauth_client_id;
        let changed_root = old.remote_root != request.remote_root;
        let mut vault_changed = false;
        if changed_client || secret.is_some() {
            let replacement = secret
                .as_ref()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            if vault.client_secret != replacement || changed_client {
                vault.client_secret = replacement;
                vault.tokens = None;
                vault_changed = true;
            }
        }
        if changed_root || vault.tokens.is_none() {
            vault_changed |= vault.root_folder_id.take().is_some();
            vault.root_name = None;
        }
        let mut next = settings.clone();
        next.sync = SyncConfig {
            mode: request.mode,
            remote_root: request.remote_root.clone(),
            proxy_mode,
            manual_proxy_url: url,
            oauth_client_id: request.oauth_client_id,
            library_id: request.library_id.or_else(|| old.library_id.clone()),
            backup_root_ids: request.backup_root_ids,
            restore_dir: request.restore_dir,
            exchange_dir: request.exchange_dir,
            exchange_pair_id: request.exchange_pair_id,
            backup_root_name: request.remote_root,
            backup_folder_id: None,
            manual_proxy_port: None,
            idle_secs: old.idle_secs,
            extra: old.extra.clone(),
        };
        if vault_changed {
            self.vault.save(&vault).map_err(vault_error)?;
        }
        let saved = match crate::settings::save(&self.data_dir, &next) {
            Ok(saved) => saved,
            Err(error) => {
                if vault_changed {
                    let rollback = old_vault
                        .as_ref()
                        .map_or_else(|| self.vault.clear(), |data| self.vault.save(data));
                    if let Err(err) = rollback {
                        self.set_account(None);
                        return Err(vault_error(err));
                    }
                }
                return Err(error);
            }
        };
        *settings = saved;
        self.set_account(vault.tokens.as_ref().map(|token| token.email.clone()));
        Ok(self.view(&settings.sync, &vault))
    }
}
