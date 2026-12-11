// 职责：定义搜索的筛选、分页和字段投影参数。
// 输入：MCP 工具接收的外部 JSON 参数和版权事实。
// 输出：可验证的分页范围及与游标关联的筛选条件。
use serde::{Deserialize, Serialize};

use crate::{models::MediaType, rights_rules::EffectiveRightsBadge};

use super::super::super::read_rights_filter as rights_filter;

pub(in crate::mcp) const SEARCH_LIMIT: u32 = 500;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::mcp::tools_read) struct SearchArgs {
    pub(super) root_id: Option<String>,
    pub(super) folder_rel: Option<String>,
    pub(super) query: Option<String>,
    pub(super) tag: Option<String>,
    #[serde(default)]
    pub(super) untagged_only: bool,
    #[serde(default)]
    pub(super) missing_certificate_only: bool,
    #[serde(default)]
    pub(super) missing: bool,
    pub(super) ai_category: Option<String>,
    pub(super) ai_mood: Option<String>,
    pub(super) media_kind: Option<MediaType>,
    rights_badge: Option<EffectiveRightsBadge>,
    rights_status: Option<rights_filter::Status>,
    pub(super) note_contains: Option<String>,
    pub(super) filename_contains: Option<String>,
    pub(super) has_note: Option<bool>,
    pub(super) has_ai: Option<bool>,
    pub(super) has_certificate: Option<bool>,
    commercial_allowed: Option<bool>,
    attribution_required: Option<bool>,
    #[serde(default = "default_limit", skip_serializing)]
    pub(super) limit: u32,
    #[serde(default, skip_serializing)]
    pub(super) offset: u32,
    #[serde(skip_serializing)]
    pub(super) cursor: Option<String>,
    #[serde(skip_serializing)]
    pub(super) fields: Option<Vec<String>>,
}

impl SearchArgs {
    pub(super) fn has_rights_filter(&self) -> bool {
        self.rights_badge.is_some()
            || self.rights_status.is_some()
            || self.commercial_allowed.is_some()
            || self.attribution_required.is_some()
    }

    pub(super) fn matches_rights(&self, facts: crate::rights_rules::RuleInput<'_>) -> bool {
        let badge = facts.badge();
        self.rights_status
            .map_or(true, |wanted| wanted.matches(facts.status, badge))
            && self.rights_badge.map_or(true, |wanted| wanted == badge)
            && self
                .commercial_allowed
                .map_or(true, |wanted| Some(wanted) == badge.commercial_allowed())
            && self
                .attribution_required
                .map_or(true, |wanted| wanted == badge.attribution_required())
    }
}

fn default_limit() -> u32 {
    50
}
