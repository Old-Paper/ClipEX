// 职责：查找可补提的缩略图记录、原子写入缺失的主色。
// 输入：AppDb、索引观察值、已在事务外提取的 CIELAB 与本机身份。
// 输出：有界候选列表；仅在索引观察仍有效时写入且不变更标签。
use rusqlite::{params, OptionalExtension, Row, TransactionBehavior};

use super::{notes::unix_ms, tags::touch_label_set, AppDb};
use crate::{
    cancel::CancelToken,
    models::{IpcError, LabColor},
};

const ELIGIBLE: &str = "m.thumb_status='ready' AND m.media_type<>'audio'
    AND m.thumb_rel_path IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM asset_colors c WHERE c.asset_id=m.asset_id)";

pub(crate) struct ColorCandidate {
    pub asset_id: String,
    pub thumb_rel_path: String,
    indexed_at: i64,
}

fn read_candidate(row: &Row<'_>) -> rusqlite::Result<ColorCandidate> {
    Ok(ColorCandidate {
        asset_id: row.get(0)?,
        thumb_rel_path: row.get(1)?,
        indexed_at: row.get(2)?,
    })
}

impl AppDb {
    pub(crate) fn color_candidate(
        &self,
        asset_id: &str,
    ) -> Result<Option<ColorCandidate>, IpcError> {
        Ok(self.read(|conn| {
            Ok(conn
                .prepare_cached(&format!(
                    "SELECT m.asset_id,m.thumb_rel_path,m.indexed_at FROM media_meta m
            WHERE m.asset_id=?1 AND {ELIGIBLE}"
                ))?
                .query_row([asset_id], read_candidate)
                .optional()?)
        })?)
    }

    pub(crate) fn color_candidates(
        &self,
        after: &str,
        limit: u32,
    ) -> Result<Vec<ColorCandidate>, IpcError> {
        Ok(self.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let mut candidates = {
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT m.asset_id,m.thumb_rel_path,m.indexed_at FROM media_meta m
                    WHERE m.asset_id>?1 AND {ELIGIBLE} ORDER BY m.asset_id LIMIT ?2"
                ))?;
                let rows = stmt.query_map(params![after, limit], read_candidate)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let remaining = limit - candidates.len() as u32;
            if remaining != 0 && !after.is_empty() {
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT m.asset_id,m.thumb_rel_path,m.indexed_at FROM media_meta m
                    WHERE m.asset_id<=?1 AND {ELIGIBLE} ORDER BY m.asset_id LIMIT ?2"
                ))?;
                let rows = stmt.query_map(params![after, remaining], read_candidate)?;
                candidates.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
            }
            tx.commit()?;
            Ok(candidates)
        })?)
    }

    pub(crate) fn insert_palette(
        &self,
        candidate: ColorCandidate,
        palette: Vec<LabColor>,
        device: String,
        cancel: CancelToken,
    ) -> Result<bool, IpcError> {
        if palette.is_empty() {
            return Ok(false);
        }
        Ok(self.writer().try_execute(move |conn| {
            if cancel.is_cancelled() {
                return Ok(false);
            }
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current: bool = tx.query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM media_meta m
                WHERE m.asset_id=?1 AND m.thumb_rel_path=?2 AND m.indexed_at=?3 AND {ELIGIBLE})"
                ),
                params![
                    candidate.asset_id,
                    candidate.thumb_rel_path,
                    candidate.indexed_at
                ],
                |r| r.get(0),
            )?;
            if !current || cancel.is_cancelled() {
                return Ok(false);
            }
            touch_label_set(&tx, &candidate.asset_id, unix_ms(), &device)?;
            {
                let mut stmt = tx.prepare_cached(
                    "INSERT INTO asset_colors(asset_id,slot,l,a,b) VALUES(?1,?2,?3,?4,?5)",
                )?;
                for (slot, c) in palette.iter().enumerate() {
                    stmt.execute(params![candidate.asset_id, slot as u8, c.l, c.a, c.b])?;
                }
            }
            tx.commit()?;
            Ok(true)
        })?)
    }
}
