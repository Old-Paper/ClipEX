// 职责：解释 MCP 版权状态筛选值，区分存储状态与生效徽章。
// 输入：JSON 状态令牌及候选素材的版权事实。
// 输出：与详情状态、既有六档徽章和历史令牌一致的比较。
use serde::{Deserialize, Serialize};

use crate::{models::LicenseStatus, rights_rules::EffectiveRightsBadge};

pub(crate) const STATUS_TOKENS: [&str; 7] = [
    "unknown",
    "unverified",
    "royalty_free",
    "attribution_required",
    "non_commercial",
    "reference_only",
    "paid_commercial",
];

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum Status {
    // Shared tokens are interpreted as manual statuses; use rights_badge to
    // require the effective badge in cases where a certificate changes it.
    Manual(LicenseStatus),
    Badge(EffectiveRightsBadge),
}

impl Status {
    pub(super) fn matches(self, status: LicenseStatus, badge: EffectiveRightsBadge) -> bool {
        match self {
            Self::Manual(wanted) => wanted == status,
            Self::Badge(wanted) => wanted == badge,
        }
    }
}
