// 职责：从已保存的授权证据自动推导音视频封面标识。
// 输入：授权类别、证书存在性、下载时间和可反查的素材来源键。
// 输出：自动标识；证据不足时保留待核实或未标注。
use crate::models::{CopyrightStatus, LicenseStatus};

pub(super) struct Evidence<'a> {
    pub status: LicenseStatus,
    pub platform: &'a str,
    pub url: &'a str,
    pub source_id: &'a str,
    pub license_label: &'a str,
    pub downloaded: bool,
    pub certificate: bool,
}

impl Evidence<'_> {
    pub(super) fn badge(&self) -> Option<CopyrightStatus> {
        use CopyrightStatus::*;
        if self.certificate {
            return Some(LicensedWithCert);
        }
        match self.status {
            LicenseStatus::NonCommercial => return Some(NonCommercial),
            LicenseStatus::AttributionRequired => return Some(AttributionRequired),
            LicenseStatus::PaidCommercial => return Some(LicensedMissingCert),
            _ => {}
        }
        if (self.downloaded && !self.source_id.is_empty() || self.platform == "pixabay")
            && self.status == LicenseStatus::RoyaltyFree
            && crate::portal::metadata::matches_recorded_asset(
                self.platform,
                self.url,
                self.source_id,
            )
        {
            match (self.platform, self.license_label) {
                ("pixabay", "" | "Pixabay Content License") => return Some(LicensedMissingCert),
                ("pexels", "Pexels License") | ("freepd", "FreePD") => return Some(CopyrightFree),
                ("mixkit", "Mixkit License")
                    if self.url.contains("/free-stock-music/")
                        || self.url.contains("/free-sound-effects/") =>
                {
                    return Some(CopyrightFree)
                }
                ("openverse" | "freesound", "CC0 1.0" | "Public Domain Mark 1.0") => {
                    return Some(CopyrightFree);
                }
                _ => {}
            }
        }
        (self.status != LicenseStatus::Unknown
            || !self.url.trim().is_empty()
            || !self.source_id.trim().is_empty())
        .then_some(UnknownPending)
    }
}

pub(super) const EFFECTIVE: &str = "CASE WHEN m.media_type IN ('audio','video') THEN
    coalesce(a.copyright_status, clipex_automatic_copyright(r.license_status, r.source_platform,
        r.source_url, r.source_asset_id, r.license_label, r.downloaded_at IS NOT NULL,
        clipex_nonblank(coalesce(r.certificate_text,'')))) END";
