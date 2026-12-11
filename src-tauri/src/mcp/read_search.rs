// 职责：按在线库、目录和元数据筛选，并用本地中文检索稳定排序。
// 输入：有界 MCP 搜索参数、在线根和 SQLite 只读快照。
// 输出：过滤后分面与分页，不触发联网、分析或原件读取。
#[path = "read_search_args.rs"]
mod args;
#[path = "read_search_cursor.rs"]
mod cursor;
#[path = "read_search_sql.rs"]
mod sql;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    path::Path,
};

use rusqlite::{named_params, Row};
use serde::Serialize;
use serde_json::Value;

use super::{
    fields::{Fields, SEARCH_FIELDS},
    invalid_args, open_root, projection, scoped_roots, specs, validate_relative,
};
use crate::{
    ai::search_local::{score, Rank, SearchFields, Terms},
    db::{tags::normalize_tag, AppDb, MediaRoot},
    identity::validate_uuid,
    models::{AiExpansion, AiFacet, AiFacets, IpcError, MediaType},
    rights_rules::CERTIFICATE_WHITESPACE,
};
use args::SearchArgs;
use cursor::{Cursor, Key};
use projection::{text, words};
use sql::QUERY;

pub(in crate::mcp) use {args::SEARCH_LIMIT, cursor::CURSOR_LIMIT};

#[derive(Serialize)]
pub(super) struct SearchPage {
    items: Vec<Value>,
    total: u64,
    offset: u32,
    limit: u32,
    facets: AiFacets,
    next_cursor: Option<String>,
}

impl SearchPage {
    fn empty(args: &SearchArgs) -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            offset: args.offset,
            limit: args.limit,
            facets: AiFacets::default(),
            next_cursor: None,
        }
    }
}

pub(super) fn search(
    db: &AppDb,
    data: &Path,
    mut args: SearchArgs,
) -> Result<SearchPage, IpcError> {
    if !(1..=SEARCH_LIMIT).contains(&args.limit) || args.offset > 10_000 {
        return Err(invalid_args());
    }
    let cursor = Cursor::new(&args)?;
    let fields = Fields::new(args.fields.take(), SEARCH_FIELDS)?;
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
        let Some(key) = folder_key(&roots[0], data, folder, args.missing)? else {
            return Ok(page);
        };
        Some(key)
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
        ":kind": args.media_kind.map(kind_name), ":tag": tag, ":missing": args.missing,
        ":tag_lo": tag.as_ref().map(|v| format!("{v}/")),
        ":tag_hi": tag.as_ref().map(|v| format!("{v}0")),
        ":untagged": args.untagged_only, ":missing_certificate": args.missing_certificate_only,
        ":category": category, ":mood": mood,
        ":note_contains": args.note_contains, ":filename_contains": args.filename_contains,
        ":has_note": args.has_note, ":has_ai": args.has_ai, ":has_certificate": args.has_certificate,
        ":folder_lo": folder.as_ref().map(|v| format!("{v}/")),
        ":folder_hi": folder.as_ref().map(|v| format!("{v}0")),
    };
    let keep = (args.offset + args.limit + 1) as usize;
    let (mut items, next) = db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let mut best: BinaryHeap<Key> = BinaryHeap::new();
        let mut categories = BTreeMap::new();
        let mut moods = BTreeMap::new();
        {
            let mut stmt = tx.prepare_cached(QUERY)?;
            let mut rows = stmt.query(bindings)?;
            while let Some(row) = rows.next()? {
                let asset_id = text(row, 0)?;
                let file_name = text(row, 1)?;
                let rel_path = text(row, 2)?;
                if validate_uuid(asset_id).is_err()
                    || validate_relative(rel_path).is_err()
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
                let entry = (Reverse(rank), asset_id.to_owned());
                if cursor.after.as_ref().is_some_and(|after| &entry <= after) {
                    continue;
                }
                if best.len() < keep {
                    best.push(entry);
                } else if let Some(mut worst) = best.peek_mut() {
                    if entry < *worst {
                        *worst = entry;
                    }
                }
            }
        }
        let mut entries = best
            .into_sorted_vec()
            .into_iter()
            .skip(args.offset as usize);
        let selected = entries
            .by_ref()
            .take(args.limit as usize)
            .collect::<Vec<_>>();
        let next = entries.next().and_then(|_| selected.last().cloned());
        let ids = selected.into_iter().map(|(_, id)| id);
        let items = projection::get(&tx, ids, args.missing, &fields)?;
        page.facets = AiFacets {
            categories: facets(categories),
            moods: facets(moods),
        };
        tx.commit()?;
        Ok((items, next))
    })?;
    if !args.missing
        && ["duration_ms", "width", "height", "frame_rate", "lufs"]
            .iter()
            .any(|field| fields.includes(field))
    {
        specs::enrich(data, &roots, &mut items);
    }
    page.items = fields.project(items)?;
    page.next_cursor = next
        .map(|key| cursor.next(key))
        .transpose()
        .map_err(|_| invalid_args())?;
    Ok(page)
}

fn folder_key(
    root: &MediaRoot,
    data: &Path,
    folder: &str,
    missing: bool,
) -> Result<Option<String>, IpcError> {
    let path = if missing {
        Path::new(&root.display_path).join(folder)
    } else {
        let Some(mut dir) = open_root(root, data) else {
            return Ok(None);
        };
        if dir.descend(folder).is_err() {
            return Ok(None);
        }
        dir.path
    };
    let key = crate::media::paths::path_key(&path).map_err(|_| invalid_args())?;
    Ok(Some(key.trim_end_matches('/').to_owned()))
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
