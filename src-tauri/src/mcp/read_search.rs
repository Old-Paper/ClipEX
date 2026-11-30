// 职责：按在线库、目录和元数据筛选，并用本地中文检索稳定排序。
// 输入：有界 MCP 搜索参数、在线根和 SQLite 只读快照。
// 输出：过滤后分面与分页，不触发联网、分析或原件读取。
#[path = "read_search_sql.rs"]
mod sql;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    path::Path,
};

use rusqlite::{named_params, Row};
use serde::{Deserialize, Serialize};

use super::super::read_rights_filter as rights_filter;
use super::{invalid_args, open_root, projection, scoped_roots, specs, validate_relative};
use crate::{
    ai::search_local::{score, Rank, SearchFields, Terms},
    db::{tags::normalize_tag, AppDb},
    models::{AiExpansion, AiFacet, AiFacets, IpcError, MediaType},
    rights_rules::{EffectiveRightsBadge, CERTIFICATE_WHITESPACE},
};
use projection::{text, words, Asset};

use sql::QUERY;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SearchArgs {
    root_id: Option<String>,
    folder_rel: Option<String>,
    query: Option<String>,
    tag: Option<String>,
    #[serde(default)]
    untagged_only: bool,
    #[serde(default)]
    missing_certificate_only: bool,
    ai_category: Option<String>,
    ai_mood: Option<String>,
    media_kind: Option<MediaType>,
    rights_badge: Option<EffectiveRightsBadge>,
    rights_status: Option<rights_filter::Status>,
    note_contains: Option<String>,
    filename_contains: Option<String>,
    has_note: Option<bool>,
    has_ai: Option<bool>,
    has_certificate: Option<bool>,
    commercial_allowed: Option<bool>,
    attribution_required: Option<bool>,
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    offset: u32,
}

impl SearchArgs {
    fn has_rights_filter(&self) -> bool {
        self.rights_badge.is_some()
            || self.rights_status.is_some()
            || self.commercial_allowed.is_some()
            || self.attribution_required.is_some()
    }

    fn matches_rights(&self, facts: crate::rights_rules::RuleInput<'_>) -> bool {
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

#[derive(Serialize)]
pub(super) struct SearchPage {
    items: Vec<Asset>,
    total: u64,
    offset: u32,
    limit: u32,
    facets: AiFacets,
}

impl SearchPage {
    fn empty(args: &SearchArgs) -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            offset: args.offset,
            limit: args.limit,
            facets: AiFacets::default(),
        }
    }
}

pub(super) fn search(db: &AppDb, data: &Path, args: SearchArgs) -> Result<SearchPage, IpcError> {
    if !(1..=100).contains(&args.limit) || args.offset > 10_000 {
        return Err(invalid_args());
    }
    let terms = Terms::new(
        args.query.as_deref().unwrap_or_default(),
        &AiExpansion::default(),
    )?;
    let tag = match checked_text(args.tag.as_deref(), 256)? {
        Some(tag) => normalize_tag(tag)?,
        None => None,
    };
    let category = checked_text(args.ai_category.as_deref(), 64)?;
    let mood = checked_text(args.ai_mood.as_deref(), 64)?;
    if let Some(folder) = &args.folder_rel {
        validate_relative(folder)?;
        if args.root_id.is_none() {
            return Err(invalid_args());
        }
    }
    let roots = scoped_roots(db, data, args.root_id.as_deref())?;
    let mut page = SearchPage::empty(&args);
    if roots.is_empty() {
        return Ok(page);
    }
    let folder = if let Some(folder) = &args.folder_rel {
        let root = &roots[0];
        let Some(mut dir) = open_root(root, data) else {
            return Ok(page);
        };
        if dir.descend(folder).is_err() {
            return Ok(page);
        }
        let key = crate::media::paths::path_key(&dir.path).map_err(|_| invalid_args())?;
        Some(key.trim_end_matches('/').to_owned())
    } else {
        None
    };
    let ids = serde_json::to_string(&roots.iter().map(|root| &root.root_id).collect::<Vec<_>>())
        .map_err(|_| invalid_args())?;
    let has_terms = !terms.is_empty();
    let rights_filtered = args.has_rights_filter();
    let bindings = named_params! {
        ":rights_filtered": rights_filtered, ":cert_ws": CERTIFICATE_WHITESPACE,
        ":fts": terms.fts_query(), ":roots": ids, ":has_terms": has_terms,
        ":kind": args.media_kind.map(kind_name), ":tag": tag,
        ":tag_lo": tag.as_ref().map(|v| format!("{v}/")),
        ":tag_hi": tag.as_ref().map(|v| format!("{v}0")),
        ":untagged": args.untagged_only, ":missing_certificate": args.missing_certificate_only,
        ":category": category, ":mood": mood,
        ":note_contains": args.note_contains, ":filename_contains": args.filename_contains,
        ":has_note": args.has_note, ":has_ai": args.has_ai, ":has_certificate": args.has_certificate,
        ":folder_lo": folder.as_ref().map(|v| format!("{v}/")),
        ":folder_hi": folder.as_ref().map(|v| format!("{v}0")),
    };
    let keep = (args.offset + args.limit) as usize;
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let mut best: BinaryHeap<(Reverse<Rank>, String)> = BinaryHeap::new();
        let mut categories = BTreeMap::new();
        let mut moods = BTreeMap::new();
        {
            let mut stmt = tx.prepare_cached(QUERY)?;
            let mut rows = stmt.query(bindings)?;
            while let Some(row) = rows.next()? {
                let file_name = text(row, 1)?;
                let rel_path = text(row, 2)?;
                if validate_relative(rel_path).is_err()
                    || rel_path.rsplit('/').next() != Some(file_name)
                {
                    continue;
                }
                if rights_filtered
                    && !args.matches_rights(projection::rule_input(row, [11, 12, 13, 14])?)
                {
                    continue;
                }
                let category = text(row, 3)?;
                let item_moods = words(text(row, 4)?);
                let rank = if has_terms {
                    rank(row, &terms, file_name, category, &item_moods)?
                } else {
                    Rank::default()
                };
                if has_terms && !rank.matched() {
                    continue;
                }
                page.total += 1;
                count(&mut categories, category);
                for mood in &item_moods {
                    count(&mut moods, mood);
                }
                let entry = (Reverse(rank), row.get::<_, String>(0)?);
                if best.len() < keep {
                    best.push(entry);
                } else if let Some(mut worst) = best.peek_mut() {
                    if entry < *worst {
                        *worst = entry;
                    }
                }
            }
        }
        let ids = best
            .into_sorted_vec()
            .into_iter()
            .skip(args.offset as usize)
            .map(|(_, id)| id);
        page.items = projection::get(&tx, ids)?;
        page.facets = AiFacets {
            categories: facets(categories),
            moods: facets(moods),
        };
        tx.commit()?;
        Ok(())
    })?;
    specs::enrich(data, &roots, &mut page.items);
    Ok(page)
}

fn rank(
    row: &Row<'_>,
    terms: &Terms,
    name: &str,
    category: &str,
    moods: &[String],
) -> rusqlite::Result<Rank> {
    Ok(score(
        terms,
        SearchFields {
            category,
            moods,
            name,
            keywords: &words(text(row, 5)?),
            summary: text(row, 6)?,
            traits: text(row, 7)?,
            note: text(row, 8)?,
            fts_hit: row.get(9)?,
            tags: &words(text(row, 10)?),
        },
    )
    .0)
}

fn count(counts: &mut BTreeMap<String, u32>, key: &str) {
    if !key.trim().is_empty() && key.chars().count() <= 64 {
        let count = counts.entry(key.to_owned()).or_default();
        *count = count.saturating_add(1);
    }
}

fn facets(counts: BTreeMap<String, u32>) -> Vec<AiFacet> {
    let mut values = counts
        .into_iter()
        .map(|(value, count)| AiFacet { value, count })
        .collect::<Vec<_>>();
    values.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
    values.truncate(20);
    values
}

fn checked_text(value: Option<&str>, max: usize) -> Result<Option<&str>, IpcError> {
    if value.is_some_and(|v| v.chars().any(char::is_control) || v.chars().count() > max) {
        return Err(invalid_args());
    }
    Ok(value.map(str::trim).filter(|v| !v.is_empty()))
}

fn kind_name(kind: MediaType) -> &'static str {
    match kind {
        MediaType::Image => "image",
        MediaType::Video => "video",
        MediaType::Audio => "audio",
        MediaType::Other => "other",
    }
}
