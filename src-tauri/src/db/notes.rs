// 职责：读取完整素材详情，保存备注并保留清空时钟。
// 输入：AppDb、规范素材 UUID、原始备注、基线版本和本机身份。
// 输出：一致快照中的详情、已提交的备注回执或当前完整备注冲突。
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::{
    cards::{card_fields, read_card, row_size},
    cards_options::RIGHTS_JOIN,
    sync_meta::NOTE_LWW_CLOCK_PATH,
    AppDb,
};
use crate::{
    identity::validate_uuid,
    models::{AssetDetail, IpcError, LabColor, NoteSaveResult, NoteWriteResult},
};

const MAX_NOTE_VERSION: i64 = 9_007_199_254_740_991; // Number.MAX_SAFE_INTEGER

impl AppDb {
    pub fn get_asset_detail(&self, asset_id: &str) -> Result<AssetDetail, IpcError> {
        validate_uuid(asset_id)?;
        self.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let fields = card_fields();
            let sql = format!(
                "SELECT {fields}, m.video_codec,
                n.body, n.updated_at AS note_clock,
                CASE WHEN l.missing=0 THEN root.display_path END AS display_path, l.rel_path
                FROM assets a LEFT JOIN locations l USING(asset_id)
                LEFT JOIN roots root USING(root_id) LEFT JOIN media_meta m USING(asset_id)
                LEFT JOIN notes n USING(asset_id) {RIGHTS_JOIN} WHERE a.asset_id = ?1"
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
                        note_updated_at: row.get("note_clock")?,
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
        expected_updated_at: Option<i64>,
        device_id: &str,
    ) -> Result<NoteWriteResult, IpcError> {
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
        self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current: Option<(Option<String>, Option<i64>)> = tx
                .query_row(
                    "SELECT n.body,n.updated_at FROM assets a
                     LEFT JOIN notes n USING(asset_id) WHERE a.asset_id=?1",
                    [&asset_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((current_body, current_version)) = current else {
                return Ok(Err(asset_not_found()));
            };
            let saved = |updated_at| {
                NoteWriteResult::Saved(NoteSaveResult {
                    updated_at,
                    has_note,
                })
            };
            // An identical retry need not touch the row, ownership, or FTS triggers.
            if let Some(version) = current_version {
                if current_body.as_deref() == Some(body.as_str()) {
                    return Ok(Ok(saved(version)));
                }
            }
            if current_version != expected_updated_at {
                return Ok(Ok(NoteWriteResult::Conflict {
                    body: current_body.unwrap_or_default(),
                    updated_at: current_version,
                }));
            }
            let updated_at = match next_note_version(unix_ms(), current_version) {
                Ok(version) => version,
                Err(error) => return Ok(Err(error)),
            };
            tx.execute(
                "INSERT INTO notes(asset_id,body,updated_at,device_id) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(asset_id) DO UPDATE SET body=excluded.body,
                     updated_at=excluded.updated_at, device_id=excluded.device_id,
                     extra_json=CASE WHEN json_type(notes.extra_json,?5) IS NOT NULL
                         THEN json_remove(notes.extra_json,?5) ELSE notes.extra_json END",
                params![asset_id, body, updated_at, device_id, NOTE_LWW_CLOCK_PATH],
            )?;
            tx.commit()?;
            Ok(Ok(saved(updated_at)))
        })?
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

/// Allocate a version that stays exact on the JavaScript IPC boundary.
pub(crate) fn next_note_version(now: i64, previous: Option<i64>) -> Result<i64, IpcError> {
    let next = previous.map_or(now, |previous| now.max(previous.saturating_add(1)));
    if !(0..=MAX_NOTE_VERSION).contains(&next) {
        return Err(IpcError::new(
            "note_version_exhausted",
            "A new note version cannot be represented safely.",
        ));
    }
    Ok(next)
}

pub(crate) fn unix_ms() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(ms).unwrap_or(i64::MAX)
}
