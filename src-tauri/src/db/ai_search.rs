// 职责：基于普通素材列表的在线作用域查询 AI 检索及其分类计数。
// 输入：筛选查询、已通过授权的可选扩写和 SQLite 只读快照。
// 输出：先过滤、再排序、最后分页的卡片，命中解释和本机分类计数。
use rusqlite::{params_from_iter, Transaction};

use super::{
    ai_search_page::ranked_page,
    cards::{card_fields, read_card, ONLINE_FROM},
    cards_options::RIGHTS_JOIN,
    cards_query::Filters,
    AppDb,
};
use crate::{
    ai::search_local::Terms,
    media::paths::current_root,
    models::{
        AiFacet, AiFacets, AiSearchRequest, AiSearchResult, AssetCardPage, AssetCardQuery, IpcError,
    },
};

pub(super) const READY: &str = "LEFT JOIN asset_ai x ON x.asset_id=a.asset_id AND x.status='ready'";

impl AppDb {
    pub fn search_ai_assets(&self, request: AiSearchRequest) -> Result<AiSearchResult, IpcError> {
        let AiSearchRequest {
            mut query,
            category,
            mood,
            expansion,
            ..
        } = request;
        let expansion = expansion.unwrap_or_default();
        let text = query.search_text.take().unwrap_or_default();
        let terms = Terms::new(&text, &expansion)?;
        let category = clean_facet(category)?;
        let mood = clean_facet(mood)?;
        let order = super::cards_options::order(&query);
        let limit = query.limit.min(200);
        let online_roots = self.ai_online_roots(query.root_id.as_deref())?;
        let (page, reasons) = self.read_cards_filtered(&query, |tx, mut filters| {
            restrict_to_online_roots(&mut filters, online_roots);
            if let Some(category) = category {
                let key = filters.bind(category);
                filters.add(format!("x.asset_category=?{key}"));
            }
            if let Some(mood) = mood {
                let key = filters.bind(mood);
                filters.add(format!(
                    "EXISTS (SELECT 1 FROM json_each(x.moods_json) j WHERE j.value=?{key})"
                ));
            }
            if terms.is_empty() {
                let filter = filters.where_clause();
                let total = tx
                    .prepare_cached(&format!(
                        "SELECT COUNT(*) {ONLINE_FROM} {READY} {} {filter}",
                        filters.rights_join
                    ))?
                    .query_row(params_from_iter(&filters.values), |r| r.get(0))?;
                let limit = filters.bind(i64::from(limit));
                let offset = filters.bind(i64::from(query.offset));
                let fields = card_fields();
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT {fields} {ONLINE_FROM} {READY} {RIGHTS_JOIN} {filter}
                     ORDER BY {order} LIMIT ?{limit} OFFSET ?{offset}"
                ))?;
                let items = stmt
                    .query_map(params_from_iter(&filters.values), read_card)?
                    .collect::<rusqlite::Result<_>>()?;
                return Ok((AssetCardPage { items, total }, vec![]));
            }
            ranked_page(
                tx,
                filters,
                &terms,
                query.offset as usize,
                limit as usize,
                query.sort_field.map(|_| order.as_str()),
            )
        })?;
        Ok(AiSearchResult {
            page,
            reasons,
            expansion,
            degraded: false,
        })
    }

    pub fn ai_list_facets(&self, root_id: Option<&str>) -> Result<AiFacets, IpcError> {
        let query = AssetCardQuery {
            root_id: root_id.map(str::to_owned),
            ..Default::default()
        };
        let online_roots = self.ai_online_roots(root_id)?;
        self.read_cards_filtered(&query, |tx, mut filters| {
            restrict_to_online_roots(&mut filters, online_roots);
            filters.add("x.asset_id IS NOT NULL".into());
            let filter = filters.where_clause();
            let categories = read_facets(
                tx,
                &filters,
                &format!(
                    "SELECT x.asset_category, COUNT(*) {ONLINE_FROM} {READY} {filter}
                 GROUP BY x.asset_category ORDER BY 2 DESC, 1"
                ),
            )?;
            let moods = read_facets(
                tx,
                &filters,
                &format!(
                    "SELECT j.value, COUNT(DISTINCT x.asset_id) {ONLINE_FROM} {READY}
                 JOIN json_each(x.moods_json) j {filter} AND j.type='text' AND trim(j.value)<>''
                 GROUP BY j.value ORDER BY 2 DESC, 1 LIMIT 20"
                ),
            )?;
            Ok(AiFacets { categories, moods })
        })
    }

    fn ai_online_roots(&self, root_id: Option<&str>) -> Result<String, IpcError> {
        let roots = match root_id {
            Some(id) => self.get_root(id)?.into_iter().collect(),
            None => self.mounted_roots()?,
        };
        let online: Vec<_> = roots
            .into_iter()
            .filter(|root| current_root(&root.display_path, &root.path_key).is_ok())
            .map(|root| root.root_id)
            .collect();
        Ok(serde_json::json!(online).to_string())
    }
}

fn restrict_to_online_roots(filters: &mut Filters, online_roots: String) {
    let roots = filters.bind(online_roots);
    filters.add(format!(
        "l.root_id IN (SELECT value FROM json_each(?{roots}))"
    ));
}

fn clean_facet(value: Option<String>) -> Result<Option<String>, IpcError> {
    let Some(value) = value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    if value.contains('\0') || value.chars().take(65).count() > 64 {
        return Err(IpcError::new("invalid_search", "检索筛选项不合法。"));
    }
    Ok(Some(value.to_owned()))
}

fn read_facets(
    tx: &Transaction<'_>,
    filters: &Filters,
    sql: &str,
) -> rusqlite::Result<Vec<AiFacet>> {
    let mut stmt = tx.prepare_cached(sql)?;
    let rows = stmt.query_map(params_from_iter(&filters.values), |r| {
        Ok(AiFacet {
            value: r.get(0)?,
            count: r.get(1)?,
        })
    })?;
    rows.collect()
}
