// 职责：组装素材卡片的新旧筛选条件并复用同一个只读快照分页。
// 输入：AppDb 与支持目录、文本、标签、星级、颜色和备注的查询 DTO。
// 输出：按素材 UUID 稳定排序的卡片页和相同条件下的总数。
use rusqlite::{params_from_iter, types::Value, OptionalExtension, Transaction};

use super::{
    cards::{card_fields, media_type_key, read_card, ONLINE_FROM},
    cards_options,
    folders::normalize_folder_filter,
    tags::{normalize_tag, validate_rating},
    AppDb,
};
use crate::{
    identity::validate_uuid,
    models::{AssetCardPage, AssetCardQuery, IpcError},
};

pub(super) const HAS_NOTE: &str =
    "EXISTS (SELECT 1 FROM notes n WHERE n.asset_id=a.asset_id AND clipex_nonblank(n.body))";
const SHORT_SEARCH: &str = "(clipex_contains_ci(l.file_name, ?{name}) OR EXISTS (
    SELECT 1 FROM notes n WHERE n.asset_id=a.asset_id AND clipex_contains_ci(n.body, ?{note})))";
const FTS_SEARCH: &str = "(clipex_contains_ci(l.file_name, ?{name}) OR a.asset_id IN (
    SELECT n.asset_id FROM note_fts JOIN notes n ON n.note_row=note_fts.rowid WHERE note_fts MATCH ?{note}))";

impl AppDb {
    pub fn list_asset_cards(&self, query: AssetCardQuery) -> Result<AssetCardPage, IpcError> {
        self.read_cards_filtered(&query, |tx, filters| {
            filters.read_page(
                tx,
                query.limit.min(200),
                query.offset,
                &cards_options::order(&query),
            )
        })
    }

    pub(super) fn read_cards_filtered<T>(
        &self,
        query: &AssetCardQuery,
        read: impl FnOnce(&Transaction<'_>, Filters) -> rusqlite::Result<T>,
    ) -> Result<T, IpcError> {
        let root = query.root_id.as_deref();
        if let Some(id) = root {
            validate_uuid(id)?;
        }
        let folder = query
            .folder_rel_path
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(normalize_folder_filter)
            .transpose()?;
        if folder.is_some() && root.is_none() {
            return Err(IpcError::new(
                "invalid_path",
                "A directory filter requires a mounted root.",
            ));
        }
        let mut filters = Filters::default();
        if let Some(id) = root {
            filters.equal("l.root_id", id.to_owned());
        }
        if let Some(kind) = query.media_type {
            filters.equal("m.media_type", media_type_key(kind).to_owned());
        }
        add_metadata_filters(&mut filters, query)?;
        cards_options::apply(&mut filters, query)?;
        if cards_options::needs_rights(query) {
            filters.rights_join = cards_options::RIGHTS_JOIN;
        }

        self.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            if let Some(threshold) = filters.imported_threshold {
                let cutoff: i64 = tx.query_row(&format!("SELECT {threshold}"), [], |r| r.get(0))?;
                let param = filters.bind(cutoff);
                filters.add(format!("a.imported_at>=?{param}"));
            }
            if let Some(id) = root.filter(|_| folder.is_some() || query.include_subfolders == Some(false)) {
                let root_key: Option<String> = tx
                    .query_row("SELECT path_key FROM roots WHERE root_id=?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                let Some(root_key) = root_key else {
                    return Ok(None);
                };
                let dir = root_key.trim_end_matches('/');
                let dir = match folder.as_deref() {
                    Some(folder) => format!("{dir}/{folder}"),
                    None => dir.to_owned(),
                };
                let lower = filters.bind(format!("{dir}/"));
                let upper = filters.bind(format!("{dir}0"));
                filters.add(format!("l.path_key>=?{lower} AND l.path_key<?{upper}"));
                if query.include_subfolders == Some(false) {
                    filters.add(format!(
                        "instr(substr(l.path_key,length(?{lower})+1),'/')=0"
                    ));
                }
            }
            let result = read(&tx, filters)?;
            tx.commit()?;
            Ok(Some(result))
        })?
        .ok_or_else(|| IpcError::new("root_not_found", "The mounted root does not exist."))
    }
}

fn add_metadata_filters(filters: &mut Filters, query: &AssetCardQuery) -> Result<(), IpcError> {
    if let Some(text) = query
        .search_text
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        let name = filters.bind(text.to_owned());
        let (sql, note) = if text.chars().take(3).count() == 3 {
            if text.contains('\0') {
                return Err(IpcError::new(
                    "invalid_search",
                    "FTS search may not contain NUL.",
                ));
            }
            (
                FTS_SEARCH,
                filters.bind(format!("\"{}\"", text.replace('"', "\"\""))),
            )
        } else {
            (SHORT_SEARCH, name)
        };
        filters.add(
            sql.replace("{name}", &name.to_string())
                .replace("{note}", &note.to_string()),
        );
    }
    if let Some(tag) = query
        .tag_prefix
        .as_deref()
        .map(normalize_tag)
        .transpose()?
        .flatten()
    {
        let lower = filters.bind(format!("{tag}/"));
        let upper = filters.bind(format!("{tag}0"));
        let exact = filters.bind(tag);
        filters.add(format!("(a.asset_id IN (SELECT asset_id FROM asset_tags WHERE tag=?{exact})
            OR a.asset_id IN (SELECT asset_id FROM asset_tags WHERE tag>=?{lower} AND tag<?{upper}))"));
    }
    if let Some(rating) = query.min_rating {
        validate_rating(rating)?;
        let rating = filters.bind(i64::from(rating));
        filters.add(format!("a.rating>=?{rating}"));
    }
    if let Some(lab) = query.color_lab {
        let tolerance = query.color_tolerance.unwrap_or(25.0);
        if ![lab.l, lab.a, lab.b, tolerance]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(IpcError::new(
                "invalid_color",
                "CIELAB and tolerance must be finite.",
            ));
        }
        let tolerance = tolerance.clamp(1.0, 100.0);
        let low = filters.bind(lab.l - tolerance);
        let high = filters.bind(lab.l + tolerance);
        let l = filters.bind(lab.l);
        let a = filters.bind(lab.a);
        let b = filters.bind(lab.b);
        let squared = filters.bind(tolerance * tolerance);
        filters.add(format!(
            "a.asset_id IN (SELECT c.asset_id FROM asset_colors c INDEXED BY colors_l
            WHERE c.l BETWEEN ?{low} AND ?{high}
            AND (c.l-?{l})*(c.l-?{l})+(c.a-?{a})*(c.a-?{a})+(c.b-?{b})*(c.b-?{b})<=?{squared})"
        ));
    }
    if query.only_with_notes == Some(true) {
        filters.add(HAS_NOTE.to_owned());
    }
    Ok(())
}

#[derive(Clone, Default)]
pub(super) struct Filters {
    clauses: Vec<String>,
    pub(super) imported_threshold: Option<&'static str>,
    pub(super) rights_join: &'static str,
    pub(super) values: Vec<Value>,
}

impl Filters {
    pub(super) fn bind(&mut self, value: impl Into<Value>) -> usize {
        self.values.push(value.into());
        self.values.len()
    }

    pub(super) fn add(&mut self, clause: String) {
        self.clauses.push(clause);
    }

    fn equal(&mut self, column: &str, value: String) {
        let param = self.bind(value);
        self.add(format!("{column}=?{param}"));
    }

    pub(super) fn where_clause(&self) -> String {
        if self.clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", self.clauses.join(" AND "))
        }
    }

    pub(super) fn read_page(
        mut self,
        tx: &Transaction<'_>,
        limit: u32,
        offset: u32,
        order: &str,
    ) -> rusqlite::Result<AssetCardPage> {
        let filter = self.where_clause();
        let rights = self.rights_join;
        let total = tx
            .prepare_cached(&format!("SELECT COUNT(*) {ONLINE_FROM} {rights} {filter}"))?
            .query_row(params_from_iter(&self.values), |row| row.get(0))?;
        let limit = self.bind(i64::from(limit));
        let offset = self.bind(i64::from(offset));
        let fields = card_fields();
        let rights = cards_options::RIGHTS_JOIN;
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT {fields} {ONLINE_FROM} {rights} {filter}
            ORDER BY {order} LIMIT ?{limit} OFFSET ?{offset}"
        ))?;
        let items = stmt
            .query_map(params_from_iter(&self.values), read_card)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(AssetCardPage { items, total })
    }
}
