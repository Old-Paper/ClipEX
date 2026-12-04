// 职责：桥接 DPAPI Vault 与单次运行的原生加密 Rclone 配置。
// 输入：绑定到授权账号及 Drive folder ID 的凭据、私有运行目录。
// 输出：磁盘不落明文的 Rclone 配置和可安全回收的刷新令牌。
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use zeroize::Zeroizing;

use super::super::{
    provider::ProviderError,
    rclone_crypto,
    vault::{TokenRecord, TokenVault, VaultData},
};

const CONFIG_LIMIT: u64 = 128 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct RcloneToken {
    #[serde(with = "protected_string")]
    access_token: Zeroizing<String>,
    #[serde(with = "protected_string")]
    refresh_token: Zeroizing<String>,
    token_type: String,
    expiry: String,
}

mod protected_string {
    use serde::{Deserialize, Deserializer, Serializer};
    use zeroize::Zeroizing;

    pub(super) fn serialize<S: Serializer>(text: &str, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(text)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Zeroizing<String>, D::Error> {
        String::deserialize(deserializer).map(Zeroizing::new)
    }
}

pub(super) struct Config {
    pub path: PathBuf,
    pub password: Zeroizing<String>,
    initial: Vec<u8>,
    data: VaultData,
}

impl Config {
    pub(super) fn write(
        dir: &Path,
        vault: &TokenVault,
        folder: &str,
    ) -> Result<Self, ProviderError> {
        let data = vault
            .load()
            .map_err(|_| ProviderError::Configuration)?
            .ok_or(ProviderError::NotConfigured)?;
        if data.root_folder_id.as_deref() != Some(folder) {
            return Err(ProviderError::NotConfigured);
        }
        let token = data.tokens.as_ref().ok_or(ProviderError::NotConfigured)?;
        let json = encode_token(token)?;
        // Vault validates client credentials and the folder ID before returning them. Token values
        // are encoded as JSON, not interpolated verbatim into the INI.
        let ini = Zeroizing::new(format!(
            "[clipex]\ntype = drive\nclient_id = {}\nclient_secret = {}\nscope = drive.file\nroot_folder_id = {}\ntoken = {}\n",
            token.client_id, token.client_secret, folder, json.as_str(),
        ));
        Self::seal(dir, &ini, data)
    }

    #[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
    pub(super) fn local_alias(dir: &Path, remote: &Path) -> Result<Self, ProviderError> {
        let path = local_path(remote)?;
        let ini = format!("[clipex]\ntype = alias\nremote = {path}\n");
        Self::seal(dir, &ini, VaultData::default())
    }

    #[cfg(all(windows, any(test, feature = "sync-smoke")))]
    pub(super) fn local_bisync_alias(dir: &Path, remote: &Path) -> Result<Self, ProviderError> {
        let path = local_path(remote)?;
        let meta = super::mirror_roots::META;
        // Bisync includes both expanded endpoint names in a single filename.
        // Keep the offline Path2 short while exposing the same remote keys.
        let ini = format!(
            "[clipex]\ntype = alias\nremote = offline:\n\
             [offline]\ntype = combine\nupstreams = {meta}=disk:\n\
             [disk]\ntype = alias\nremote = {path}\n"
        );
        Self::seal(dir, &ini, VaultData::default())
    }

    fn seal(dir: &Path, ini: &str, data: VaultData) -> Result<Self, ProviderError> {
        let password = rclone_crypto::new_password()?;
        let initial = rclone_crypto::seal(ini.as_bytes(), &password)?;
        let path = dir.join("rclone.conf");
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        output.write_all(&initial)?;
        output.sync_all()?;
        Ok(Self {
            path,
            password,
            initial,
            data,
        })
    }

    pub(super) fn save_refresh(mut self, vault: &TokenVault) -> Result<(), ProviderError> {
        let mut encoded = Vec::new();
        File::open(&self.path)?
            .take(CONFIG_LIMIT + 1)
            .read_to_end(&mut encoded)?;
        if encoded == self.initial {
            return Ok(());
        }
        if encoded.len() as u64 > CONFIG_LIMIT {
            return Err(ProviderError::Configuration);
        }
        let ini = rclone_crypto::open(&encoded, &self.password)?;
        let refreshed = decode_token(&ini)?;
        let token = self
            .data
            .tokens
            .as_mut()
            .ok_or(ProviderError::NotConfigured)?;
        let expiry = OffsetDateTime::parse(&refreshed.expiry, &Rfc3339)
            .map_err(|_| ProviderError::Configuration)?
            .unix_timestamp();
        if expiry < token.expires_at {
            return Ok(());
        }
        token.access_token.clone_from(&refreshed.access_token);
        // Google's refresh response may omit the refresh token; keep the old one in that case.
        if !refreshed.refresh_token.is_empty() {
            token.refresh_token.clone_from(&refreshed.refresh_token);
        }
        token.token_type.clone_from(&refreshed.token_type);
        token.expires_at = expiry;
        vault
            .save(&self.data)
            .map_err(|_| ProviderError::Configuration)
    }
}

#[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
fn local_path(remote: &Path) -> Result<&str, ProviderError> {
    let path = remote.to_str().ok_or(ProviderError::InvalidPath)?;
    if !remote.is_absolute() || path.contains(['\n', '\r']) {
        return Err(ProviderError::InvalidPath);
    }
    Ok(path)
}

fn encode_token(token: &TokenRecord) -> Result<Zeroizing<String>, ProviderError> {
    let expiry = OffsetDateTime::from_unix_timestamp(token.expires_at)
        .map_err(|_| ProviderError::Configuration)?
        .format(&Rfc3339)
        .map_err(|_| ProviderError::Configuration)?;
    serde_json::to_string(&RcloneToken {
        access_token: Zeroizing::new(token.access_token.clone()),
        refresh_token: Zeroizing::new(token.refresh_token.clone()),
        token_type: token.token_type.clone(),
        expiry,
    })
    .map(Zeroizing::new)
    .map_err(|_| ProviderError::Configuration)
}

fn decode_token(bytes: &[u8]) -> Result<RcloneToken, ProviderError> {
    let ini = std::str::from_utf8(bytes).map_err(|_| ProviderError::Configuration)?;
    let mut in_remote = false;
    let mut found = None;
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            in_remote = line == "[clipex]";
        } else if in_remote {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "token" {
                    if found.is_some() {
                        return Err(ProviderError::Configuration);
                    }
                    found = Some(
                        serde_json::from_str(value.trim())
                            .map_err(|_| ProviderError::Configuration)?,
                    );
                }
            }
        }
    }
    found.ok_or(ProviderError::Configuration)
}
