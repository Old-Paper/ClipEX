// 职责：声明音视频版权标识的固定预设和批量设置契约。
// 输入：IPC JSON 或 SQLite 中的固定状态值。
// 输出：由 serde 校验、ts-rs 导出的类型及 SQLite 值转换。
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use rusqlite::ToSql;
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CopyrightStatus {
    CopyrightFree,
    LicensedWithCert,
    LicensedMissingCert,
    AttributionRequired,
    NonCommercial,
    Copyrighted,
    UnknownPending,
}

impl CopyrightStatus {
    pub(crate) const ALL: [Self; 7] = [
        Self::CopyrightFree,
        Self::LicensedWithCert,
        Self::LicensedMissingCert,
        Self::AttributionRequired,
        Self::NonCommercial,
        Self::Copyrighted,
        Self::UnknownPending,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::CopyrightFree => "copyright_free",
            Self::LicensedWithCert => "licensed_with_cert",
            Self::LicensedMissingCert => "licensed_missing_cert",
            Self::AttributionRequired => "attribution_required",
            Self::NonCommercial => "non_commercial",
            Self::Copyrighted => "copyrighted",
            Self::UnknownPending => "unknown_pending",
        }
    }

    pub(crate) fn from_token(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == value)
    }
}

impl FromSql for CopyrightStatus {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let token = value.as_str()?;
        Self::from_token(token)
            .ok_or_else(|| FromSqlError::Other(format!("Unexpected copyright status: {token}").into()))
    }
}

impl ToSql for CopyrightStatus {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok((*self).as_str().into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SetAssetCopyrightStatusesRequest {
    pub asset_ids: Vec<String>,
    pub copyright_status: Option<CopyrightStatus>,
}

impl<'de> Deserialize<'de> for SetAssetCopyrightStatusesRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Request {
            asset_ids: Vec<String>,
            // Make absence an error, but accept an explicit null as a clear.
            #[serde(deserialize_with = "Option::deserialize")]
            copyright_status: Option<CopyrightStatus>,
        }
        let Request { asset_ids, copyright_status } = Request::deserialize(deserializer)?;
        Ok(Self { asset_ids, copyright_status })
    }
}
