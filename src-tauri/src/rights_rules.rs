// 职责：集中派生版权生效徽章与剪辑使用规则。
// 输入：可选版权记录，或 MCP 从只读索引取得的最小版权事实。
// 输出：确定性的使用条件、证书提示及可复制署名，不读取文件或网络。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::models::{AssetRights, LicenseStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveRightsBadge {
    PixabayCertified,
    FreeCommercial,
    AttributionCommercial,
    PaidCommercial,
    NonCommercial,
    Unverified,
}

impl EffectiveRightsBadge {
    pub(crate) const ALL: [Self; 6] = [
        Self::PixabayCertified,
        Self::FreeCommercial,
        Self::AttributionCommercial,
        Self::PaidCommercial,
        Self::NonCommercial,
        Self::Unverified,
    ];

    pub(crate) fn safety_weight(self) -> u8 {
        match self {
            Self::PixabayCertified => 0,
            Self::FreeCommercial => 1,
            Self::AttributionCommercial => 2,
            Self::NonCommercial => 3,
            Self::Unverified => 4,
            // Paid licensing needs independent confirmation before use.
            Self::PaidCommercial => 5,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::PixabayCertified => "Pixabay 证书商用",
            Self::FreeCommercial => "免费可商用",
            Self::AttributionCommercial => "署名可商用",
            Self::PaidCommercial => "付费可商用",
            Self::NonCommercial => "不可商用",
            Self::Unverified => "待核实",
        }
    }

    pub(crate) fn commercial_allowed(self) -> Option<bool> {
        match self {
            Self::NonCommercial => Some(false),
            Self::Unverified => None,
            _ => Some(true),
        }
    }

    pub(crate) fn attribution_required(self) -> bool {
        self == Self::AttributionCommercial
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RightsRule {
    pub effective_badge: EffectiveRightsBadge,
    pub effective_label: String,
    pub commercial_allowed: Option<bool>,
    pub attribution_required: bool,
    pub certificate_verified: bool,
    pub certificate_recommended: bool,
    pub usage_rule: String,
    pub attribution_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct AssetRightsView {
    pub record: Option<AssetRights>,
    pub rights_rule: RightsRule,
}

impl AssetRightsView {
    pub(crate) fn new(record: Option<AssetRights>) -> Self {
        let rights_rule = evaluate_rights_rule(record.as_ref());
        Self {
            record,
            rights_rule,
        }
    }
}

#[derive(Default)]
pub(crate) struct RuleInput<'a> {
    pub status: LicenseStatus,
    pub platform: &'a str,
    pub license_label: &'a str,
    pub has_certificate: bool,
}

impl RuleInput<'_> {
    fn is_pixabay(&self) -> bool {
        [self.platform, self.license_label]
            .into_iter()
            .any(|value| {
                value
                    .as_bytes()
                    .windows(7)
                    .any(|word| word.eq_ignore_ascii_case(b"Pixabay"))
            })
    }

    pub(crate) fn badge(&self) -> EffectiveRightsBadge {
        use EffectiveRightsBadge as Badge;
        match self.status {
            LicenseStatus::NonCommercial => Badge::NonCommercial,
            LicenseStatus::PaidCommercial => Badge::PaidCommercial,
            LicenseStatus::AttributionRequired => Badge::AttributionCommercial,
            _ if self.has_certificate && self.is_pixabay() => Badge::PixabayCertified,
            LicenseStatus::RoyaltyFree => Badge::FreeCommercial,
            LicenseStatus::Unknown => Badge::Unverified,
        }
    }

    pub(crate) fn evaluate(&self, author: &str, source: &str, url: &str) -> RightsRule {
        use EffectiveRightsBadge as Badge;
        let badge = self.badge();
        let certificate_recommended =
            badge == Badge::FreeCommercial && self.is_pixabay() && !self.has_certificate;
        let usage_rule = match badge {
            Badge::PixabayCertified => "可用于商用剪辑，请随项目保留 Pixabay 证书以便复核。",
            Badge::FreeCommercial if certificate_recommended => {
                "可用于商用剪辑，建议补存 Pixabay 授权证书以便复核。"
            }
            Badge::FreeCommercial => "可用于商用剪辑，无须付费或署名，仍须遵守原许可的其他限制。",
            Badge::AttributionCommercial => "可用于商用剪辑，但须按许可在片尾或发布说明中署名。",
            Badge::PaidCommercial => "须先购买或确认覆盖项目用途的授权，再用于商用剪辑。",
            Badge::NonCommercial => {
                "仅可用于原许可允许的非商用剪辑，不得用于商单、广告或变现发布。"
            }
            Badge::Unverified => "使用前请核实原许可，确认前不要用于商用剪辑。",
        };
        let attribution_required = badge.attribution_required();
        RightsRule {
            effective_badge: badge,
            effective_label: badge.label().into(),
            commercial_allowed: badge.commercial_allowed(),
            attribution_required,
            certificate_verified: badge == Badge::PixabayCertified,
            certificate_recommended,
            usage_rule: usage_rule.into(),
            attribution_line: attribution_required
                .then(|| attribution(author, source, url))
                .flatten(),
        }
    }
}

pub fn evaluate_rights_rule(rights: Option<&AssetRights>) -> RightsRule {
    let Some(rights) = rights else {
        return RuleInput::default().evaluate("", "", "");
    };
    RuleInput {
        status: rights.license_status,
        platform: &rights.source_platform,
        license_label: &rights.license_label,
        // Keep the whitespace definition identical to the SQL presence check.
        has_certificate: !rights
            .certificate_text
            .trim_matches(certificate_whitespace)
            .is_empty(),
    }
    .evaluate(
        &rights.author_name,
        &rights.source_platform,
        &rights.source_url,
    )
}

pub(crate) const CERTIFICATE_WHITESPACE: &str = " \u{9}\u{a}\u{b}\u{c}\u{d}\u{85}\u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}";

fn certificate_whitespace(ch: char) -> bool {
    CERTIFICATE_WHITESPACE.contains(ch)
}

fn attribution(author: &str, platform: &str, url: &str) -> Option<String> {
    let (author, platform, url) = (author.trim(), platform.trim(), url.trim());
    let source = match (platform.is_empty(), url.is_empty()) {
        (true, true) => String::new(),
        (false, true) => platform.to_owned(),
        (true, false) => url.to_owned(),
        (false, false) => format!("{platform}（{url}）"),
    };
    match (author.is_empty(), source.is_empty()) {
        (true, true) => None,
        (true, false) => Some(format!("来源：{source}")),
        (false, true) => Some(format!("素材：{author}")),
        (false, false) => Some(format!("素材：{author} · 来源：{source}")),
    }
}
