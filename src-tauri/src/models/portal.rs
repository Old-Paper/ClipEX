// 职责：定义素材网站点、视口、待归档摘要与主窗口请求契约。
// 输入：本地 UI 选择、经过清洗的页面元数据与队列状态。
// 输出：Rust / ts-rs DTO，不返回暂存路径、证书原文或浏览器凭据。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{LicenseStatus, MediaType};

// The frozen portal keeps its original four choices and wire labels.
#[derive(Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "LicenseStatus")]
enum LegacyPortalLicenseStatus {
    Unverified,
    RoyaltyFree,
    AttributionRequired,
    ReferenceOnly,
}

mod portal_status {
    use super::{LegacyPortalLicenseStatus, LicenseStatus};
    use serde::{Deserialize, Serialize};

    pub(super) fn serialize<S: serde::Serializer>(
        status: &LicenseStatus,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let legacy = match *status {
            LicenseStatus::Unknown => LegacyPortalLicenseStatus::Unverified,
            LicenseStatus::NonCommercial => LegacyPortalLicenseStatus::ReferenceOnly,
            LicenseStatus::RoyaltyFree => LegacyPortalLicenseStatus::RoyaltyFree,
            LicenseStatus::AttributionRequired => LegacyPortalLicenseStatus::AttributionRequired,
            LicenseStatus::PaidCommercial => {
                return Err(serde::ser::Error::custom("not a portal status"))
            }
        };
        legacy.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<LicenseStatus, D::Error> {
        Ok(
            match LegacyPortalLicenseStatus::deserialize(deserializer)? {
                LegacyPortalLicenseStatus::Unverified => LicenseStatus::Unknown,
                LegacyPortalLicenseStatus::ReferenceOnly => LicenseStatus::NonCommercial,
                LegacyPortalLicenseStatus::RoyaltyFree => LicenseStatus::RoyaltyFree,
                LegacyPortalLicenseStatus::AttributionRequired => {
                    LicenseStatus::AttributionRequired
                }
            },
        )
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, TS)]
pub struct PortalSite {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, TS)]
pub struct PortalViewport {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl PortalViewport {
    pub(crate) fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .into_iter()
            .all(|n| n.is_finite() && (0.0..=32768.0).contains(&n))
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PortalMode {
    #[default]
    Archive,
    Silent,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PortalNavigation {
    Back,
    Forward,
    Reload,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, TS)]
pub struct PortalDestination {
    pub root_id: String,
    pub rel_dir: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, TS)]
#[serde(default)]
pub struct PortalTargets {
    pub fallback: Option<PortalDestination>,
    pub audio: Option<PortalDestination>,
    pub video: Option<PortalDestination>,
    pub image: Option<PortalDestination>,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, TS,
)]
#[serde(rename_all = "snake_case")]
pub enum PortalContentKind {
    Sfx,
    Music,
    Video,
    Image,
    #[default]
    Other,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
pub struct PortalDirectoryMemory {
    pub kind: PortalContentKind,
    pub rel_dir: String,
}

#[derive(Clone, Debug, Serialize, TS)]
pub struct PortalInboxCount {
    pub root_id: String,
    pub count: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
pub struct PortalDownloadView {
    pub id: String,
    pub stem: String,
    pub extension: String,
    pub media_type: MediaType,
    #[serde(default)]
    pub content_kind: PortalContentKind,
    pub source_platform: String,
    pub source_asset_id: String,
    pub source_url: String,
    pub author_name: String,
    #[serde(with = "portal_status")]
    #[ts(as = "LegacyPortalLicenseStatus")]
    pub license_status: LicenseStatus,
    pub license_label: String,
    pub tags: Vec<String>,
    pub has_certificate: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
pub struct PortalArchiveRequest {
    pub id: String,
    pub stem: String,
    pub destination: PortalDestination,
    pub tags: Vec<String>,
    pub author_name: String,
    #[serde(with = "portal_status")]
    #[ts(as = "LegacyPortalLicenseStatus")]
    pub license_status: LicenseStatus,
    pub license_label: String,
}

#[derive(Clone, Debug, Default, Serialize, TS)]
pub struct PortalChange {
    pub root_id: Option<String>,
    pub asset_id: Option<String>,
    pub notice: Option<String>,
}
