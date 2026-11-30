// 职责：读取当前素材位置、写入本地 AI 洞察，以及查询批量候选。
// 输入：AppDb、已验证素材/库 UUID、洗净的识别结果。
// 输出：只读视图或一次单写者更新；不访问备注、标签或同步表。
use rusqlite::{params, OptionalExtension, Row};

use crate::{
    identity::validate_uuid,
    models::{AiProviderKind, AiStatus, AssetAi, IpcError, MediaType},
};

use super::{AppDb, MediaRoot};

pub(crate) struct AiLocation {
    pub root: MediaRoot,
    pub relative: String,
    pub media_type: MediaType,
    pub duration_ms: Option<i64>,
    pub thumb_rel_path: Option<String>,
    pub indexed_fingerprint: String,
}

pub(crate) struct AiCandidate {
    pub asset_id: String,
    pub relative: String,
    pub analyzed_fingerprint: Option<String>,
}

impl AppDb {
    pub(crate) fn ai_location(
        &self,
        asset_id: &str,
        root_id: Option<&str>,
    ) -> Result<AiLocation, IpcError> {
        validate_scope(asset_id, root_id)?;
        self.read(|conn| {
            Ok(conn.query_row(
                "SELECT r.root_id,r.display_path,r.path_key,l.rel_path,m.media_type,m.duration_ms,
                        CASE WHEN m.thumb_status='ready' THEN m.thumb_rel_path END,
                        a.size_bytes || ':' || (l.file_mtime / 10000)
                 FROM locations l JOIN roots r USING(root_id) JOIN assets a USING(asset_id)
                 LEFT JOIN media_meta m USING(asset_id)
                 WHERE l.asset_id=?1 AND l.missing=0 AND (?2 IS NULL OR l.root_id=?2)",
                params![asset_id, root_id],
                |row| {
                    Ok(AiLocation {
                        root: MediaRoot { root_id: row.get(0)?, display_path: row.get(1)?, path_key: row.get(2)? },
                        relative: row.get(3)?,
                        media_type: match row.get::<_, Option<String>>(4)?.as_deref() {
                            Some("image") => MediaType::Image,
                            Some("video") => MediaType::Video,
                            Some("audio") => MediaType::Audio,
                            _ => MediaType::Other,
                        },
                        duration_ms: row.get(5)?,
                        thumb_rel_path: row.get(6)?,
                        indexed_fingerprint: row.get(7)?,
                    })
                },
            ).optional()?)
        })?.ok_or_else(offline)
    }

    pub(crate) fn ai_candidate_page(
        &self,
        root_id: &str,
        after: &str,
    ) -> Result<Vec<AiCandidate>, IpcError> {
        Ok(self.read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT l.asset_id,l.rel_path,x.source_fingerprint FROM locations l
                 LEFT JOIN asset_ai x USING(asset_id)
                 WHERE l.root_id=?1 AND l.missing=0 AND l.asset_id>?2 ORDER BY l.asset_id LIMIT 256",
            )?;
            let rows = stmt.query_map(params![root_id, after], |row| {
                Ok(AiCandidate { asset_id: row.get(0)?, relative: row.get(1)?, analyzed_fingerprint: row.get(2)? })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?)
    }

    pub(crate) fn ai_read(
        &self,
        asset_id: &str,
        root_id: Option<&str>,
    ) -> Result<Option<AssetAi>, IpcError> {
        validate_scope(asset_id, root_id)?;
        Ok(self.read(|conn| {
            Ok(conn.query_row(
                "SELECT x.asset_id,x.status,x.asset_category,x.summary,x.moods_json,x.keywords_json,
                        x.media_traits,x.provider_kind,x.model_id,x.source_fingerprint,x.error_code,x.analyzed_at,x.updated_at
                 FROM asset_ai x JOIN locations l USING(asset_id)
                 WHERE x.asset_id=?1 AND (?2 IS NULL OR l.root_id=?2)",
                params![asset_id, root_id],
                read_record,
            ).optional()?)
        })?)
    }

    pub(crate) fn ai_store(
        &self,
        result: AssetAi,
        root_id: String,
        relative: String,
    ) -> Result<(), IpcError> {
        let changed = self.writer().execute(move |conn| {
            conn.execute(
                "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,
                   media_traits,provider_kind,model_id,source_fingerprint,error_code,analyzed_at,updated_at)
                 SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?12
                 WHERE EXISTS(SELECT 1 FROM locations WHERE asset_id=?1 AND root_id=?13 AND rel_path=?14 AND missing=0)
                 ON CONFLICT(asset_id) DO UPDATE SET status=excluded.status, asset_category=excluded.asset_category,
                   summary=excluded.summary,moods_json=excluded.moods_json,keywords_json=excluded.keywords_json,
                   media_traits=excluded.media_traits,provider_kind=excluded.provider_kind,model_id=excluded.model_id,
                   source_fingerprint=excluded.source_fingerprint,error_code=excluded.error_code,
                   analyzed_at=excluded.analyzed_at,updated_at=max(asset_ai.updated_at+1,excluded.updated_at)",
                params![result.asset_id, result.status.name(), result.asset_category, result.summary,
                    serde_json::json!(result.moods).to_string(), serde_json::json!(result.keywords).to_string(),
                    result.media_traits, result.provider_kind.name(), result.model_id, result.source_fingerprint,
                    result.error_code,result.analyzed_at,root_id,relative],
            )
        })?;
        if changed == 0 {
            return Err(offline());
        }
        Ok(())
    }

    pub(crate) fn ai_delete(&self, asset_id: &str, root_id: Option<&str>) -> Result<(), IpcError> {
        validate_scope(asset_id, root_id)?;
        let asset = asset_id.to_owned();
        let root = root_id.map(str::to_owned);
        self.writer().execute(move |conn| {
            conn.execute(
                "DELETE FROM asset_ai WHERE asset_id=?1 AND
                 EXISTS(SELECT 1 FROM locations WHERE asset_id=?1 AND (?2 IS NULL OR root_id=?2))",
                params![asset, root],
            )
        })?;
        Ok(())
    }
}

fn validate_scope(asset: &str, root: Option<&str>) -> Result<(), IpcError> {
    validate_uuid(asset)?;
    if let Some(root) = root {
        validate_uuid(root)?;
    }
    Ok(())
}

fn offline() -> IpcError {
    IpcError::new("ai_offline", "素材不在当前在线库中。")
}

fn read_record(row: &Row<'_>) -> rusqlite::Result<AssetAi> {
    fn terms(row: &Row<'_>, column: usize) -> rusqlite::Result<Vec<String>> {
        serde_json::from_str(&row.get::<_, String>(column)?).map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                Box::new(err),
            )
        })
    }
    Ok(AssetAi {
        asset_id: row.get(0)?,
        status: match row.get::<_, String>(1)?.as_str() {
            "ready" => AiStatus::Ready,
            "unsupported" => AiStatus::Unsupported,
            _ => AiStatus::Failed,
        },
        asset_category: row.get(2)?,
        summary: row.get(3)?,
        moods: terms(row, 4)?,
        keywords: terms(row, 5)?,
        media_traits: row.get(6)?,
        provider_kind: match row.get::<_, String>(7)?.as_str() {
            "gemini" => AiProviderKind::Gemini,
            "local" => AiProviderKind::Local,
            _ => AiProviderKind::OpenAi,
        },
        model_id: row.get(8)?,
        source_fingerprint: row.get(9)?,
        error_code: row.get(10)?,
        analyzed_at: row.get(11)?,
        updated_at: row.get(12)?,
        stale: false,
    })
}
