// 职责：解码检索候选并计算离线相关性。
// 输入：候选行字段与已校验检索词。
// 输出：相关性和命中理由。
use rusqlite::Row;

use crate::ai::search_local::{score, Rank, SearchFields, Terms};

pub(super) fn read_rank(row: &Row<'_>, terms: &Terms) -> rusqlite::Result<(Rank, Vec<String>)> {
    fn text<'a>(row: &'a Row<'_>, column: usize) -> rusqlite::Result<&'a str> {
        let value = row.get_ref(column)?;
        match value {
            rusqlite::types::ValueRef::Null => Ok(""),
            _ => value.as_str().map_err(|err| {
                rusqlite::Error::FromSqlConversionFailure(column, value.data_type(), Box::new(err))
            }),
        }
    }
    fn words(value: &str) -> Vec<String> {
        serde_json::from_str(value).unwrap_or_default()
    }
    Ok(score(
        terms,
        SearchFields {
            name: text(row, 1)?,
            category: text(row, 2)?,
            moods: &words(text(row, 3)?),
            keywords: &words(text(row, 4)?),
            summary: text(row, 5)?,
            traits: text(row, 6)?,
            note: text(row, 7)?,
            fts_hit: row.get(8)?,
            tags: &words(text(row, 9)?),
        },
    ))
}
