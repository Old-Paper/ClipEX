// 职责：定义版权状态、版权专用 IPC 契约与便携字段验证。
// 输入：用户编辑、快照版权记录与复核时的来源 URL。
// 输出：唯一的共享 Rust/TS 契约及不包含原文的校验错误。
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::Url;

use super::IpcError;
use crate::identity::validate_uuid;

pub const CERTIFICATE_MAX_BYTES: usize = 256 * 1024;
pub(crate) const MAX_RIGHTS_MS: i64 = 9_007_199_254_740_991;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, TS)]
#[ts(rename_all = "snake_case")]
#[ts(rename = "ManualLicenseStatus")]
pub enum LicenseStatus {
    #[default]
    #[ts(rename = "unknown")]
    Unverified,
    RoyaltyFree,
    AttributionRequired,
    #[ts(rename = "non_commercial")]
    ReferenceOnly,
    PaidCommercial,
}

impl LicenseStatus {
    // Keep existing portal suggestions and Rust callers source-compatible.
    #[allow(non_upper_case_globals)]
    pub const Unknown: Self = Self::Unverified;
    #[allow(non_upper_case_globals)]
    pub const NonCommercial: Self = Self::ReferenceOnly;

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::RoyaltyFree => "royalty_free",
            Self::AttributionRequired => "attribution_required",
            Self::NonCommercial => "non_commercial",
            Self::PaidCommercial => "paid_commercial",
        }
    }

    pub(crate) fn from_token(token: &str) -> Option<Self> {
        match token {
            "unknown" | "unverified" => Some(Self::Unknown),
            "royalty_free" => Some(Self::RoyaltyFree),
            "attribution_required" => Some(Self::AttributionRequired),
            "non_commercial" | "reference_only" => Some(Self::NonCommercial),
            "paid_commercial" => Some(Self::PaidCommercial),
            _ => None,
        }
    }
}

impl Serialize for LicenseStatus {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LicenseStatus {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let token = String::deserialize(deserializer)?;
        Self::from_token(&token).ok_or_else(|| serde::de::Error::custom("invalid license status"))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct AssetRights {
    pub asset_id: String,
    pub license_status: LicenseStatus,
    pub source_platform: String,
    pub author_name: String,
    pub source_url: String,
    pub source_asset_id: String,
    pub license_label: String,
    #[ts(type = "number | null")]
    pub downloaded_at: Option<i64>,
    pub certificate_text: String,
    #[ts(type = "number | null")]
    pub certificate_saved_at: Option<i64>,
    #[ts(type = "number")]
    pub updated_at: i64,
    pub device_id: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveAssetRightsRequest {
    pub asset_id: String,
    pub license_status: LicenseStatus,
    pub source_platform: String,
    pub author_name: String,
    pub source_url: String,
    pub source_asset_id: String,
    pub license_label: String,
    #[ts(type = "number | null")]
    pub downloaded_at: Option<i64>,
    /// Omit to preserve; send an empty string to clear.
    #[ts(optional)]
    pub certificate_text: Option<String>,
}

impl AssetRights {
    pub(crate) fn is_meaningful(&self) -> bool {
        self.license_status != LicenseStatus::Unverified
            || [
                &self.source_platform,
                &self.author_name,
                &self.source_url,
                &self.source_asset_id,
                &self.license_label,
            ]
            .iter()
            .any(|value| !value.trim().is_empty())
            || self.downloaded_at.is_some()
            || !self.certificate_text.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<(), IpcError> {
        validate_uuid(&self.asset_id)?;
        validate_uuid(&self.device_id)?;
        self.validate_source_fields()?;
        validate_certificate(&self.certificate_text)?;
        if !(1..=MAX_RIGHTS_MS).contains(&self.updated_at) {
            return Err(IpcError::new(
                "invalid_rights_clock",
                "Invalid rights record clock.",
            ));
        }
        match (self.certificate_text.is_empty(), self.certificate_saved_at) {
            (true, None) => Ok(()),
            (false, Some(at)) if (1..=self.updated_at).contains(&at) => Ok(()),
            _ => Err(IpcError::new(
                "invalid_certificate_time",
                "Invalid certificate save time.",
            )),
        }
    }

    pub(crate) fn validate_source_fields(&self) -> Result<(), IpcError> {
        validate_source_key(&self.source_platform, &self.source_asset_id)?;
        validate_text("author_name", &self.author_name, 256)?;
        validate_text("license_label", &self.license_label, 256)?;
        if !self.source_url.is_empty() {
            validate_source_url(&self.source_url)?;
        }
        if self
            .downloaded_at
            .is_some_and(|at| !(0..=MAX_RIGHTS_MS).contains(&at))
        {
            return Err(IpcError::new(
                "invalid_download_time",
                "Invalid UTC download time.",
            ));
        }
        Ok(())
    }
}

pub(crate) fn validate_source_key(platform: &str, id: &str) -> Result<(), IpcError> {
    validate_text("source_platform", platform, 128)?;
    validate_text("source_asset_id", id, 128)
}

fn validate_text(field: &'static str, value: &str, limit: usize) -> Result<(), IpcError> {
    if value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(IpcError::new(
            "invalid_rights_field",
            format!("{field} must contain at most {limit} characters and no control characters."),
        ));
    }
    Ok(())
}

pub(crate) fn validate_certificate(text: &str) -> Result<(), IpcError> {
    if text.len() > CERTIFICATE_MAX_BYTES {
        return Err(IpcError::new(
            "certificate_too_large",
            "Certificate exceeds 256 KiB (UTF-8).",
        ));
    }
    Ok(())
}

pub(crate) fn validate_source_url(raw: &str) -> Result<Url, IpcError> {
    let invalid = || {
        IpcError::new(
            "invalid_source_url",
            "Expected a valid HTTP or HTTPS source URL.",
        )
    };
    if raw.chars().count() > 2048 || raw.chars().any(forbidden_url_char) {
        return Err(invalid());
    }
    let (scheme, rest) = raw.split_once("://").ok_or_else(invalid)?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(invalid());
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid());
    }
    // Inspect the literal path: the WHATWG parser normalizes away dot segments.
    let path = tail.split(['?', '#']).next().unwrap_or_default();
    let mut decoded = decode_percent(raw.as_bytes()).ok_or_else(invalid)?;
    let mut decoded_path = path.as_bytes().to_vec();
    for depth in 0..=8 {
        if std::str::from_utf8(&decoded).map_or(true, |text| text.chars().any(forbidden_url_char))
            || decoded_path
                .split(|&byte| byte == b'/')
                .any(|seg| matches!(seg, b"." | b".."))
        {
            return Err(invalid());
        }
        // Nested escapes are not trusted either; a decoded literal '%' may be ordinary text.
        let next_path = decode_percent_lossy(&decoded_path);
        let next = decode_percent_lossy(&decoded);
        if next.len() == decoded.len() && next_path.len() == decoded_path.len() {
            break;
        }
        if depth == 8 {
            return Err(invalid());
        }
        decoded = next;
        decoded_path = next_path;
    }
    let parsed = Url::parse(raw).map_err(|_| invalid())?;
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid());
    }
    Ok(parsed)
}

fn forbidden_url_char(ch: char) -> bool {
    ch.is_control() || ch.is_whitespace() || matches!(ch, '\\' | '"' | '<' | '>' | '`')
}

fn hex(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|value| value as u8)
}

fn decode_percent(bytes: &[u8]) -> Option<Vec<u8>> {
    decode_percent_inner(bytes, true)
}

fn decode_percent_lossy(bytes: &[u8]) -> Vec<u8> {
    decode_percent_inner(bytes, false).expect("non-strict percent decoding is infallible")
}

fn decode_percent_inner(mut bytes: &[u8], strict: bool) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&byte, rest)) = bytes.split_first() {
        if byte == b'%' {
            if let [hi, lo, tail @ ..] = rest {
                if let (Some(hi), Some(lo)) = (hex(*hi), hex(*lo)) {
                    decoded.push(hi * 16 + lo);
                    bytes = tail;
                    continue;
                }
            }
            if strict {
                return None;
            }
        }
        decoded.push(byte);
        bytes = rest;
    }
    Some(decoded)
}

#[cfg(test)]
#[path = "rights_tests.rs"]
mod tests;
