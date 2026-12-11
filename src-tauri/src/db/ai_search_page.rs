// 职责：在同一个只读快照中选取并回填排序资产页。
// 输入：结构化过滤、字面 FTS 查询和分页参数。
// 输出：完整计数、稳定排序、搜索命中原因；FTS 语法错误时回退 LIKE。
use std::{cmp::Reverse, collections::BinaryHeap};

use rusqlite::{params_from_iter, Transaction};

use super::{
    ai_search::READY,
    ai_search_rank::read_rank,
    cards::{card_fields, read_card, ONLINE_FROM},
    cards_options::RIGHTS_JOIN,
    cards_query::Filters,
};
use crate::{
    ai::search_local::{Rank, Terms},
    models::{AiSearchHit, AssetCardPage, AssetCardView},
};

const CHUNK: usize = 200;

pub(super) fn ranked_page(
    tx: &Transaction<'_>,
    filters: Filters,
    terms: &Terms,
    offset: usize,
    limit: usize,
    order: Option<&str>,
) -> rusqlite::Result<(AssetCardPage, Vec<AiSearchHit>)> {
    ranked_page_retry(tx, filters, terms, offset, limit, order, &terms.fts_query())
}

fn ranked_page_retry(
    tx: &Transaction<'_>,
    filters: Filters,
    terms: &Terms,
    offset: usize,
    limit: usize,
    order: Option<&str>,
    fts: &str,
) -> rusqlite::Result<(AssetCardPage, Vec<AiSearchHit>)> {
    ranked_page_with(tx, filters.clone(), terms, offset, limit, order, Some(fts)).or_else(|error| {
        if is_fts_syntax(&error) {
            ranked_page_with(tx, filters, terms, offset, limit, order, None)
        } else {
            Err(error)
        }
    })
}

fn is_fts_syntax(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(code, Some(message))
        if code.extended_code == rusqlite::ffi::SQLITE_ERROR
            && (message.starts_with("fts5: syntax error") || message.starts_with("unterminated string")))
}

fn like_literal(text: &str) -> String {
    format!(
        "%{}%",
        text.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

fn ranked_page_with(
    tx: &Transaction<'_>,
    mut filters: Filters,
    terms: &Terms,
    offset: usize,
    limit: usize,
    order: Option<&str>,
    fts: Option<&str>,
) -> rusqlite::Result<(AssetCardPage, Vec<AiSearchHit>)> {
    let sorted = order.is_some();
    let ordering = order.map_or(String::new(), |order| format!("ORDER BY {order}"));
    let (prefix, hit, join) = if let Some(fts) = fts {
        let bind = filters.bind(fts.to_owned());
        (format!("WITH hits AS MATERIALIZED (SELECT rowid FROM asset_ai_fts WHERE asset_ai_fts MATCH ?{bind})"),
         "hits.rowid IS NOT NULL".to_owned(), "LEFT JOIN hits ON hits.rowid=x.rowid")
    } else {
        let bind = filters.bind(like_literal(&terms.literal));
        (String::new(), format!("(l.file_name LIKE ?{bind} ESCAPE '\\' OR COALESCE(n.body, '') LIKE ?{bind} ESCAPE '\\'
          OR COALESCE(x.summary, '') LIKE ?{bind} ESCAPE '\\' OR EXISTS (SELECT 1 FROM asset_tags t
          WHERE t.asset_id=a.asset_id AND t.tag LIKE ?{bind} ESCAPE '\\'))"), "")
    };
    let filter = filters.where_clause();
    let sql = format!(
        "{prefix}
         SELECT a.asset_id, l.file_name, x.asset_category, x.moods_json, x.keywords_json,
           x.summary, x.media_traits, n.body, {hit},
           (SELECT json_group_array(t.tag) FROM asset_tags t WHERE t.asset_id=a.asset_id)
         {ONLINE_FROM} {READY} {}
         LEFT JOIN notes n ON n.asset_id=a.asset_id {join}
         {filter} {ordering}",
        filters.rights_join
    );
    let mut stmt = tx.prepare_cached(&sql)?;
    let mut candidates = stmt.query(params_from_iter(&filters.values))?;
    // Keep only the requested prefix of the complete ranked result, not every
    // candidate or its indexed text. Bounds are not used to pre-page SQL rows.
    let mut best: BinaryHeap<Reverse<Ranked>> = BinaryHeap::new();
    let keep = if limit == 0 {
        0
    } else {
        offset.saturating_add(limit)
    };
    let mut total = 0;
    let mut selected = Vec::new();
    while let Some(row) = candidates.next()? {
        if fts.is_none() && !row.get::<_, bool>(8)? {
            continue;
        }
        let (rank, reasons) = read_rank(row, terms)?;
        if rank.matched() {
            total += 1;
            if sorted && (total <= offset || selected.len() >= limit) {
                continue;
            }
            let entry = Ranked {
                rank,
                id: row.get(0)?,
                reasons,
            };
            if sorted {
                selected.push(entry);
            } else if best.len() < keep {
                best.push(Reverse(entry));
            } else if let Some(mut worst) = best.peek_mut() {
                if entry > worst.0 {
                    *worst = Reverse(entry);
                }
            }
        }
    }
    if !sorted {
        let mut prefix = best.into_iter().map(|r| r.0).collect::<Vec<_>>();
        prefix.sort_unstable_by(|a, b| b.cmp(a));
        selected.extend(prefix.into_iter().skip(offset));
    }
    let mut cards = std::collections::HashMap::with_capacity(selected.len());
    let fields = card_fields();
    for chunk in selected.chunks(CHUNK) {
        let binds = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT {fields} {ONLINE_FROM} {RIGHTS_JOIN} WHERE a.asset_id IN ({binds})");
        let mut stmt = tx.prepare_cached(&sql)?;
        let rows = stmt.query_map(
            params_from_iter(chunk.iter().map(|entry| &entry.id)),
            read_card,
        )?;
        for row in rows {
            let card: AssetCardView = row?;
            cards.insert(card.asset_id.clone(), card);
        }
    }
    let mut items = Vec::with_capacity(selected.len());
    let mut reasons = Vec::with_capacity(selected.len());
    for entry in selected {
        if let Some(card) = cards.remove(&entry.id) {
            items.push(card);
            reasons.push(AiSearchHit {
                asset_id: entry.id,
                reasons: entry.reasons,
            });
        }
    }
    Ok((
        AssetCardPage {
            items,
            total: total as u64,
        },
        reasons,
    ))
}

struct Ranked {
    rank: Rank,
    id: String,
    reasons: Vec<String>,
}

impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank
            .cmp(&other.rank)
            .then_with(|| other.id.cmp(&self.id))
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Ranked {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_fts_retries_with_escaped_like() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        super::super::connection::register_functions(&conn).unwrap();
        conn.create_scalar_function(
            "clipex_nonblank",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            |_| Ok(true),
        )
        .unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE assets(asset_id TEXT, rating INTEGER, size_bytes INTEGER, copyright_status TEXT);
            CREATE TABLE locations(asset_id TEXT, missing INTEGER, file_name TEXT);
            CREATE TABLE media_meta(asset_id TEXT, media_type TEXT, ext TEXT, width INTEGER,
                height INTEGER, duration_ms INTEGER, thumb_status TEXT, thumb_rel_path TEXT);
            CREATE TABLE asset_ai(asset_id TEXT, status TEXT, asset_category TEXT, moods_json TEXT,
                keywords_json TEXT, summary TEXT, media_traits TEXT);
            CREATE TABLE notes(asset_id TEXT, body TEXT);
            CREATE TABLE asset_rights(asset_id TEXT, license_status TEXT, source_platform TEXT,
                source_url TEXT, source_asset_id TEXT, license_label TEXT, downloaded_at INTEGER, certificate_text TEXT);
            CREATE TABLE asset_tags(asset_id TEXT, tag TEXT);
            CREATE VIRTUAL TABLE asset_ai_fts USING fts5(summary);
            INSERT INTO assets(asset_id,rating,size_bytes) VALUES ('one',0,1),('other',0,1);
            INSERT INTO locations VALUES ('one',0,'one.png'),('other',0,'other.png');
            INSERT INTO notes VALUES ('one','payload %_\ end'),('other','payload abc end');
            INSERT INTO asset_ai VALUES ('one','ready',NULL,'[]','[]','test',NULL);
            INSERT INTO asset_ai_fts VALUES ('test');
        "#,
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        let terms = Terms::new(r"%_\", &Default::default()).unwrap();
        let malformed = "\"unterminated";
        let error = ranked_page_with(
            &tx,
            Filters::default(),
            &terms,
            0,
            10,
            None,
            Some(malformed),
        )
        .unwrap_err();
        assert!(is_fts_syntax(&error), "{error}");
        let (page, _) = ranked_page_retry(
            &tx,
            Filters::default(),
            &terms,
            0,
            10,
            Some("l.file_name DESC"),
            malformed,
        )
        .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].asset_id, "one");
    }
}
