// 职责：读取完整素材详情，保存备注并保留清空时钟。
// 输入：AppDb、规范素材 UUID、原始备注和本机身份。
// 输出：一致快照中的详情或已提交的备注回执。
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::{
    cards::{read_card, row_size, CARD_FIELDS},
    AppDb,
};
use crate::{
    identity::validate_uuid,
    models::{AssetDetail, IpcError, LabColor, NoteSaveResult},
};

impl AppDb {
    pub fn get_asset_detail(&self, asset_id: &str) -> Result<AssetDetail, IpcError> {
        validate_uuid(asset_id)?;
        self.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let sql = format!(
                "SELECT {CARD_FIELDS}, m.video_codec,
                n.body, n.updated_at, r.display_path, l.rel_path
                FROM assets a LEFT JOIN locations l USING(asset_id)
                LEFT JOIN roots r USING(root_id) LEFT JOIN media_meta m USING(asset_id)
                LEFT JOIN notes n USING(asset_id) WHERE a.asset_id = ?1"
            );
            let detail = tx
                .query_row(&sql, [asset_id], |row| {
                    let root: Option<String> = row.get("display_path")?;
                    let relative: Option<String> = row.get("rel_path")?;
                    let abs_path = root
                        .zip(relative)
                        .map(|(root, rel)| display_path(&root, &rel));
                    let card = read_card(row)?;
                    Ok(AssetDetail {
                        size_bytes: row_size(&card),
                        card,
                        abs_path,
                        video_codec: row.get("video_codec")?,
                        note_body: row.get::<_, Option<String>>("body")?.unwrap_or_default(),
                        note_updated_at: row.get("updated_at")?,
                        tags: Vec::new(),
                        colors: Vec::new(),
                    })
                })
                .optional()?;
            let Some(mut detail) = detail else {
                return Ok(None);
            };
            detail.tags = super::tags::read_tags(&tx, asset_id)?;
            detail.colors = {
                let mut stmt = tx.prepare_cached(
                    "SELECT l,a,b FROM asset_colors WHERE asset_id=?1 ORDER BY slot",
                )?;
                let rows = stmt.query_map([asset_id], |r| {
                    Ok(LabColor {
                        l: r.get(0)?,
                        a: r.get(1)?,
                        b: r.get(2)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            tx.commit()?;
            Ok(Some(detail))
        })?
        .ok_or_else(asset_not_found)
    }

    pub fn upsert_note(
        &self,
        asset_id: &str,
        mut body: String,
        device_id: &str,
    ) -> Result<NoteSaveResult, IpcError> {
        validate_uuid(asset_id)?;
        validate_uuid(device_id)?;
        if body.len() > 256 * 1024 {
            return Err(IpcError::new(
                "note_too_large",
                "Note exceeds 256 KiB (UTF-8).",
            ));
        }
        let has_note = !body.trim().is_empty();
        if !has_note {
            body.clear();
        }
        let asset_id = asset_id.to_owned();
        let device_id = device_id.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let updated_at = tx
                    .query_row(
                        "INSERT INTO notes(asset_id,body,updated_at,device_id)
                SELECT asset_id,?2,?3,?4 FROM assets WHERE asset_id=?1
                ON CONFLICT(asset_id) DO UPDATE SET body=excluded.body,
                    updated_at=CASE WHEN notes.body<>excluded.body
                        THEN max(notes.updated_at+1,excluded.updated_at) ELSE notes.updated_at END,
                    device_id=CASE WHEN notes.body<>excluded.body
                        THEN excluded.device_id ELSE notes.device_id END
                RETURNING updated_at",
                        params![asset_id, body, unix_ms(), device_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                tx.commit()?;
                Ok(updated_at.map(|updated_at| NoteSaveResult {
                    updated_at,
                    has_note,
                }))
            })?
            .ok_or_else(asset_not_found)
    }
}

fn display_path(root: &str, relative: &str) -> String {
    let root = if let Some(rest) = root.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        root.strip_prefix(r"\\?\").unwrap_or(root).to_owned()
    };
    Path::new(&root)
        .join(relative)
        .to_string_lossy()
        .into_owned()
}

pub(super) fn asset_not_found() -> IpcError {
    IpcError::new(
        "asset_not_found",
        "An asset ID was not found in the local index.",
    )
}

pub(crate) fn unix_ms() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(ms).unwrap_or(i64::MAX)
}
