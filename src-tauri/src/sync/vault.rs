// 职责：以当前用户 DPAPI 加密、验证并原子替换 Google 同步凭据。
// 输入：应用本地同步目录、OAuth 客户端配置与授权结果。
// 输出：单个 oauth_tokens.bin；错误不包含任何路径、凭据或系统响应。
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

const FILE_NAME: &str = "oauth_tokens.bin";
const MAX_VAULT_SIZE: usize = 128 * 1024;
const VAULT_VERSION: u16 = 1;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TokenRecord {
    pub client_id: String,
    pub client_secret: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub token_type: String,
    pub subject: String,
    pub email: String,
    pub name: String,
}

impl TokenRecord {
    pub(crate) fn is_valid(&self) -> bool {
        client_value_valid(&self.client_id)
            && client_value_valid(&self.client_secret)
            && opaque_token_valid(&self.access_token)
            && opaque_token_valid(&self.refresh_token)
            && self.expires_at > 0
            && self.token_type.eq_ignore_ascii_case("Bearer")
            && !self.subject.is_empty()
            && self.subject.len() <= 255
            && self.subject.bytes().all(|b| b.is_ascii_graphic())
            && !self.email.is_empty()
            && self.email.len() <= 320
            && !self
                .email
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            && self.name.len() <= 1024
            && !self.name.chars().any(char::is_control)
    }
}

pub(super) fn client_value_valid(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 512
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub(super) fn opaque_token_valid(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 8 * 1024 && raw.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultData {
    pub client_secret: Option<String>,
    pub tokens: Option<TokenRecord>,
    pub root_folder_id: Option<String>,
    pub root_name: Option<String>,
}

#[derive(Serialize)]
struct VaultEnvelopeRef<'a> {
    version: u16,
    data: &'a VaultData,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct VaultEnvelope {
    version: u16,
    data: Option<VaultData>,
}

impl VaultData {
    fn is_valid(&self) -> bool {
        if self
            .client_secret
            .as_deref()
            .is_some_and(|secret| !client_value_valid(secret))
        {
            return false;
        }
        if let Some(tokens) = &self.tokens {
            if !tokens.is_valid()
                || self.client_secret.as_deref() != Some(tokens.client_secret.as_str())
            {
                return false;
            }
        }
        match (&self.root_folder_id, &self.root_name) {
            (None, None) => true,
            (Some(id), Some(name)) if self.tokens.is_some() => {
                !id.is_empty()
                    && id.len() <= 256
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                    && !name.trim().is_empty()
                    && name.len() <= 1024
                    && !name.chars().any(char::is_control)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VaultError {
    #[error("credential vault could not be read")]
    Read,
    #[error("credential vault could not be written atomically")]
    Write,
    #[error("credential vault could not be cleared")]
    Clear,
    #[error("credential vault is invalid or damaged")]
    Invalid,
    #[error("Windows user credential encryption failed")]
    Protect,
    #[error("Windows user credential decryption failed")]
    Unprotect,
    #[error("credential vault is unsupported on this platform")]
    Unsupported,
}

/// A single account slot; callers serialize read-modify-write and sidecar access.
#[derive(Clone)]
pub struct TokenVault {
    path: PathBuf,
}

impl TokenVault {
    pub fn new(sync_dir: impl AsRef<Path>) -> Self {
        Self {
            path: sync_dir.as_ref().join(FILE_NAME),
        }
    }

    pub fn load(&self) -> Result<Option<VaultData>, VaultError> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(VaultError::Read),
        };
        let mut encrypted = Vec::new();
        file.take(MAX_VAULT_SIZE as u64 + 1)
            .read_to_end(&mut encrypted)
            .map_err(|_| VaultError::Read)?;
        if encrypted.is_empty() || encrypted.len() > MAX_VAULT_SIZE {
            return Err(VaultError::Invalid);
        }
        let cleartext = dpapi(&encrypted, false)?;
        let envelope: VaultEnvelope =
            serde_json::from_slice(&cleartext).map_err(|_| VaultError::Invalid)?;
        let data = envelope.data.ok_or(VaultError::Invalid)?;
        if envelope.version != VAULT_VERSION || !data.is_valid() {
            return Err(VaultError::Invalid);
        }
        Ok(Some(data))
    }

    pub fn save(&self, data: &VaultData) -> Result<(), VaultError> {
        if !data.is_valid() {
            return Err(VaultError::Invalid);
        }
        let envelope = VaultEnvelopeRef {
            version: VAULT_VERSION,
            data,
        };
        let cleartext =
            Zeroizing::new(serde_json::to_vec(&envelope).map_err(|_| VaultError::Invalid)?);
        let encrypted = dpapi(&cleartext, true)?;
        if encrypted.len() > MAX_VAULT_SIZE {
            return Err(VaultError::Invalid);
        }
        // A vault path always has a parent because new() adds a leaf file name.
        let parent = self.path.parent().ok_or(VaultError::Write)?;
        fs::create_dir_all(parent).map_err(|_| VaultError::Write)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| VaultError::Write)?;
        temp.write_all(&encrypted).map_err(|_| VaultError::Write)?;
        temp.as_file().sync_all().map_err(|_| VaultError::Write)?;
        temp.persist(&self.path).map_err(|_| VaultError::Write)?;
        Ok(())
    }

    pub fn clear(&self) -> Result<(), VaultError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err(VaultError::Clear),
        }
    }
}

#[path = "oauth_dpapi.rs"]
mod platform;
use platform::dpapi;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_invalid_vault_never_fabricates_identity() {
        let dir = tempfile::tempdir().unwrap();
        let vault = TokenVault::new(dir.path());
        assert!(vault.load().unwrap().is_none());
        let bad = VaultData {
            tokens: Some(TokenRecord::default()),
            ..VaultData::default()
        };
        assert_eq!(vault.save(&bad), Err(VaultError::Invalid));
        assert!(vault.load().unwrap().is_none());
        vault.clear().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip_atomic_replace_corruption_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let vault = TokenVault::new(dir.path());
        let mut data = VaultData {
            client_secret: Some("synthetic-client-secret".into()),
            tokens: Some(TokenRecord {
                client_id: "test.apps.googleusercontent.com".into(),
                client_secret: "synthetic-client-secret".into(),
                access_token: "synthetic-access-token".into(),
                refresh_token: "synthetic-refresh-token".into(),
                expires_at: 1234,
                token_type: "Bearer".into(),
                subject: "test-subject".into(),
                email: "test@example.invalid".into(),
                name: "测试".into(),
            }),
            root_folder_id: Some("test-folder".into()),
            root_name: Some("ClipEX_Backup".into()),
        };
        vault.save(&data).unwrap();
        let encrypted = fs::read(&vault.path).unwrap();
        for secret in [
            b"synthetic-client-secret".as_slice(),
            b"synthetic-access-token",
            b"synthetic-refresh-token",
        ] {
            assert!(!encrypted.windows(secret.len()).any(|part| part == secret));
        }
        assert_eq!(
            vault.load().unwrap().unwrap().root_folder_id.as_deref(),
            Some("test-folder")
        );
        data.tokens.as_mut().unwrap().access_token = "synthetic-new-token".into();
        vault.save(&data).unwrap();
        assert_eq!(
            vault.load().unwrap().unwrap().tokens.unwrap().access_token,
            "synthetic-new-token"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::write(&vault.path, b"arbitrary broken vault").unwrap();
        assert!(matches!(vault.load(), Err(VaultError::Unprotect)));
        vault.clear().unwrap();
        assert!(vault.load().unwrap().is_none());
    }
}
