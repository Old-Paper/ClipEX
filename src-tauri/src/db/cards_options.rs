// 职责：将卡片查询选项转换为参数化谓词与白名单顺序。
// 输入：共享查询 DTO 与分页 SQL 参数缓冲。
// 输出：可组合的筛选及可重复的全序。
use super::{cards_query::Filters, copyright_evidence::EFFECTIVE};
use crate::models::{
    AssetCardQuery, AssetSortDir, AssetSortField, CardMediaKind, CardRightsFilter, ImportedWithin,
    IpcError,
};
use crate::rights_rules::EffectiveRightsBadge as Badge;

const CERT: &str = "clipex_nonblank(coalesce(r.certificate_text,''))";
const RIGHTS: &str = "clipex_rights_weight(r.license_status,r.source_platform,r.license_label,clipex_nonblank(coalesce(r.certificate_text,'')))";
const NAME: &str = "l.file_name COLLATE NATURAL_NOCASE";
pub(super) const RIGHTS_JOIN: &str = "LEFT JOIN asset_rights r ON r.asset_id=a.asset_id";

pub(super) fn order(query: &AssetCardQuery) -> String {
    use AssetSortField::*;
    let direction = match query.sort_dir.unwrap_or_default() {
        AssetSortDir::Asc => "ASC",
        AssetSortDir::Desc => "DESC",
    };
    let (value, nulls_last) = match query.sort_field.unwrap_or_default() {
        ImportedAt => ("a.imported_at", true),
        CreatedAt => ("l.file_created", true),
        ModifiedAt => ("l.file_mtime", false),
        Name => return format!("{NAME} {direction}, a.asset_id ASC"),
        Kind => ("CASE m.media_type WHEN 'video' THEN 0 WHEN 'audio' THEN 1 WHEN 'image' THEN 2 ELSE 3 END", false),
        RightsStatus => (RIGHTS, false),
        Size => ("a.size_bytes", true),
        Rating => ("nullif(a.rating,0)", true),
        Duration => ("m.duration_ms", true),
    };
    let nulls = if nulls_last { " NULLS LAST" } else { "" };
    format!("{value} {direction}{nulls}, {NAME} ASC, a.asset_id ASC")
}

pub(super) fn needs_rights(query: &AssetCardQuery) -> bool {
    query.sort_field == Some(AssetSortField::RightsStatus)
        || query.copyright_statuses.as_ref().is_some_and(|s| !s.is_empty())
        || query
            .rights_badges
            .as_ref()
            .is_some_and(|items| !items.is_empty())
}

pub(super) fn apply(filters: &mut Filters, query: &AssetCardQuery) -> Result<(), IpcError> {
    if let Some(kinds) = &query.media_kinds {
        list(
            filters,
            "m.media_type",
            kinds.iter().map(|kind| match kind {
                CardMediaKind::Video => "video".to_owned(),
                CardMediaKind::Audio => "audio".to_owned(),
                CardMediaKind::Image => "image".to_owned(),
            }),
        );
    }
    if let Some(statuses) = query.copyright_statuses.as_deref().filter(|s| !s.is_empty()) {
        let mut clauses = Vec::new();
        // Bound parameter count by the preset set, even for repeated IPC values.
        for status in crate::models::CopyrightStatus::ALL {
            if statuses.contains(&Some(status)) {
                let param = filters.bind(status.as_str().to_owned());
                clauses.push(format!("({EFFECTIVE})=?{param}"));
            }
        }
        if statuses.contains(&None) {
            clauses.push(format!("({EFFECTIVE}) IS NULL"));
        }
        filters.add("m.media_type IN ('audio','video')".to_owned());
        filters.add(format!("({})", clauses.join(" OR ")));
    }
    if let Some(ratings) = &query.ratings {
        for &rating in ratings {
            super::tags::validate_rating(rating)?;
        }
        list(filters, "a.rating", ratings.iter().map(|&n| i64::from(n)));
    }
    if let Some(rights) = &query.rights_badges {
        let mut clauses = Vec::new();
        for &filter in rights {
            use CardRightsFilter::*;
            let badge = match filter {
                MissingCertificate => {
                    clauses.push(format!("NOT {CERT}"));
                    continue;
                }
                Unfilled => {
                    clauses.push(format!("(r.asset_id IS NULL OR (r.license_status IN ('unknown','unverified') AND NOT {CERT} AND NOT clipex_nonblank(r.source_platform) AND NOT clipex_nonblank(r.source_url) AND NOT clipex_nonblank(r.source_asset_id) AND NOT clipex_nonblank(r.author_name) AND NOT clipex_nonblank(r.license_label)))"));
                    continue;
                }
                PixabayCertified => Badge::PixabayCertified,
                FreeCommercial => Badge::FreeCommercial,
                AttributionCommercial => Badge::AttributionCommercial,
                PaidCommercial => Badge::PaidCommercial,
                NonCommercial => Badge::NonCommercial,
                Unverified => Badge::Unverified,
            };
            let param = filters.bind(i64::from(badge.safety_weight()));
            clauses.push(format!("{RIGHTS}=?{param}"));
        }
        if !clauses.is_empty() {
            filters.add(format!("({})", clauses.join(" OR ")));
        }
    }
    let (min, max) = (query.duration_min_secs, query.duration_max_secs);
    if [min, max]
        .into_iter()
        .flatten()
        .any(|n| !n.is_finite() || n < 0.0)
        || matches!((min,max), (Some(lo),Some(hi)) if lo > hi)
    {
        return Err(IpcError::new(
            "invalid_duration",
            "Duration bounds must be finite, nonnegative and ordered.",
        ));
    }
    for (bound, operator) in [(min, ">="), (max, "<=")] {
        if let Some(secs) = bound {
            let param = filters.bind(secs);
            filters.add(format!("m.duration_ms / 1000.0 {operator} ?{param}"));
        }
    }
    if let Some(within) = query.imported_within {
        let threshold = match within {
            ImportedWithin::Today => "unixepoch('now','localtime','start of day','utc') * 1000",
            ImportedWithin::Last7d => "unixepoch('now','-7 days') * 1000",
            ImportedWithin::Last30d => "unixepoch('now','-30 days') * 1000",
        };
        filters.imported_threshold = Some(threshold);
    }
    if let Some(untagged) = query.untagged {
        filters.add(format!(
            "EXISTS (SELECT 1 FROM asset_tags t WHERE t.asset_id=a.asset_id) = {}",
            i32::from(!untagged)
        ));
    }
    if let Some(has_note) = query.has_note {
        filters.add(format!(
            "{} = {}",
            super::cards_query::HAS_NOTE,
            i32::from(has_note)
        ));
    }
    Ok(())
}

fn list<T: Into<rusqlite::types::Value>>(
    filters: &mut Filters,
    column: &str,
    values: impl Iterator<Item = T>,
) {
    let params: Vec<_> = values
        .map(|value| format!("?{}", filters.bind(value)))
        .collect();
    if !params.is_empty() {
        filters.add(format!("{column} IN ({})", params.join(",")));
    }
}
