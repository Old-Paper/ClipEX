// 职责：后台按素材 UUID 查找待补齐数据，仅在原索引代次匹配时提交探测结果。
// 输入：已提交的挂载位置、文件快照、探测元数据与取消令牌。
// 输出：有界待处理 ID 页及原子条件提交结果；不做文件系统操作。
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::{AppDb, DbError, MediaRoot};
use crate::{
    cancel::CancelToken,
    media::{fingerprint::Stamp, probe::ProbeResult},
    models::{MediaType, ThumbStatus},
};

pub(crate) const PENDING_FINGERPRINT: &str = "pending";

pub(crate) enum IdentityCommit {
    Verified,
    Rebound { asset_id: String, indexed_at: i64 },
    Stale,
}

#[derive(Clone)]
pub(crate) struct EnrichmentWork {
    pub id: String,
    pub root: MediaRoot,
    pub key: String,
    pub relative: String,
    pub stamp: Stamp,
    pub digest: String,
    pub indexed_at: i64,
    pub kind: MediaType,
    pub ext: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<i64>,
}

impl AppDb {
    /// Historical failed rows have no cause code. Retry one oldest-first batch per user action.
    pub(crate) fn retry_failed_av(&self) -> Result<Vec<String>, DbError> {
        self.writer().try_execute(|conn| {
            let mut stmt = conn.prepare_cached(
                "UPDATE media_meta SET thumb_status='pending', indexed_at=max(indexed_at+1,?1)
                 WHERE asset_id IN (
                    SELECT m.asset_id FROM media_meta m JOIN locations l USING(asset_id)
                        JOIN roots r USING(root_id)
                    WHERE m.media_type IN ('audio','video') AND m.thumb_status='failed' AND l.missing=0
                    ORDER BY m.indexed_at, m.asset_id LIMIT 64
                 ) RETURNING asset_id",
            )?;
            let rows = stmt.query_map([super::notes::unix_ms()], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub(crate) fn pending_enrichment(
        &self,
        after: &str,
        limit: usize,
    ) -> Result<Vec<String>, DbError> {
        self.read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT m.asset_id FROM media_meta m JOIN locations l USING(asset_id)
                    JOIN roots r USING(root_id)
                   WHERE m.asset_id>?1 AND m.thumb_status='pending' AND l.missing=0
                   ORDER BY m.asset_id LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![after, limit], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub(crate) fn work_for_enrichment(&self, id: &str) -> Result<Option<EnrichmentWork>, DbError> {
        self.read(|conn| {
            Ok(conn
                .query_row(
                    "SELECT r.root_id,r.display_path,r.path_key,l.path_key,l.rel_path,
                        a.size_bytes,l.file_mtime,a.fingerprint,m.indexed_at,m.media_type,m.ext,
                        m.width,m.height,m.duration_ms
                   FROM media_meta m JOIN assets a USING(asset_id)
                    JOIN locations l USING(asset_id) JOIN roots r USING(root_id)
                   WHERE m.asset_id=?1 AND m.thumb_status='pending' AND l.missing=0",
                    [id],
                    |r| {
                        let kind = match r.get_ref(9)?.as_str()? {
                            "image" => MediaType::Image,
                            "video" => MediaType::Video,
                            "audio" => MediaType::Audio,
                            _ => MediaType::Other,
                        };
                        Ok(EnrichmentWork {
                            id: id.to_owned(),
                            root: MediaRoot {
                                root_id: r.get(0)?,
                                display_path: r.get(1)?,
                                path_key: r.get(2)?,
                            },
                            key: r.get(3)?,
                            relative: r.get(4)?,
                            stamp: Stamp {
                                size: r.get(5)?,
                                mtime: r.get(6)?,
                            },
                            digest: r.get(7)?,
                            indexed_at: r.get(8)?,
                            kind,
                            ext: r.get(10)?,
                            width: r.get(11)?,
                            height: r.get(12)?,
                            duration_ms: r.get(13)?,
                        })
                    },
                )
                .optional()?)
        })
    }

    pub(crate) fn commit_enrichment_identity(
        &self,
        work: EnrichmentWork,
        digest: String,
        cancel: CancelToken,
    ) -> Result<IdentityCommit, DbError> {
        self.writer().try_execute(move |conn| {
            if cancel.is_cancelled() || work.digest != PENDING_FINGERPRINT {
                return Ok(IdentityCommit::Stale);
            }
            let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let eligible: bool = txn.query_row(
                "SELECT EXISTS (SELECT 1 FROM media_meta m JOIN assets a USING(asset_id)
                    JOIN locations l USING(asset_id) JOIN roots r USING(root_id)
                   WHERE m.asset_id=?1 AND m.thumb_status='pending' AND m.indexed_at=?2
                     AND l.root_id=?3 AND l.rel_path=?4 AND l.path_key=?5 AND l.missing=0
                     AND a.size_bytes=?6 AND l.file_mtime=?7 AND a.fingerprint=?8
                     AND r.path_key=?9 AND r.display_path=?10)",
                params![work.id, work.indexed_at, work.root.root_id, work.relative, work.key,
                    work.stamp.size, work.stamp.mtime, work.digest, work.root.path_key,
                    work.root.display_path],
                |row| row.get(0),
            )?;
            if !eligible || cancel.is_cancelled() {
                return Ok(IdentityCommit::Stale);
            }
            let result = match super::fast_rebind::try_rebind(
                &txn, &work.id, &work.root.root_id, work.stamp.size, &digest,
            )? {
                Some(asset_id) => {
                    let indexed_at = txn.query_row(
                        "SELECT indexed_at FROM media_meta WHERE asset_id=?1",
                        [&asset_id],
                        |row| row.get(0),
                    )?;
                    IdentityCommit::Rebound { asset_id, indexed_at }
                }
                None => {
                    txn.execute(
                        "UPDATE assets SET fingerprint=?1 WHERE asset_id=?2",
                        params![digest, work.id],
                    )?;
                    IdentityCommit::Verified
                }
            };
            if cancel.is_cancelled() {
                return Ok(IdentityCommit::Stale);
            }
            txn.commit()?;
            Ok(result)
        })
    }

    pub(crate) fn commit_enrichment(
        &self,
        work: EnrichmentWork,
        digest: String,
        result: ProbeResult,
        cancel: CancelToken,
    ) -> Result<bool, DbError> {
        self.writer().try_execute(move |conn| {
            if cancel.is_cancelled() || (work.digest != PENDING_FINGERPRINT && work.digest != digest) {
                return Ok(false);
            }
            let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let changed = txn.execute(
                "UPDATE media_meta SET width=coalesce(?1,width),height=coalesce(?2,height),
                        duration_ms=coalesce(?3,duration_ms),video_codec=coalesce(?4,video_codec),
                        thumb_status=?5,thumb_rel_path=?6
                   WHERE asset_id=?7 AND thumb_status='pending' AND indexed_at=?8 AND EXISTS (
                    SELECT 1 FROM assets a JOIN locations l USING(asset_id) JOIN roots r USING(root_id)
                    WHERE a.asset_id=?7 AND l.root_id=?9 AND l.rel_path=?10 AND l.path_key=?11
                      AND a.size_bytes=?12 AND l.file_mtime=?13 AND a.fingerprint=?14 AND l.missing=0
                      AND r.path_key=?15 AND r.display_path=?16)",
                params![result.width,result.height,result.duration_ms,result.video_codec,
                    status_key(result.thumb_status),result.thumb_rel_path,work.id,work.indexed_at,
                    work.root.root_id,work.relative,work.key,work.stamp.size,work.stamp.mtime,
                    work.digest,work.root.path_key,work.root.display_path],
            )? != 0;
            if changed && work.digest == PENDING_FINGERPRINT {
                txn.execute("UPDATE assets SET fingerprint=?1 WHERE asset_id=?2", params![digest, work.id])?;
            }
            if cancel.is_cancelled() {
                return Ok(false);
            }
            txn.commit()?;
            Ok(changed)
        })
    }
}

fn status_key(status: ThumbStatus) -> &'static str {
    match status {
        ThumbStatus::Pending => "pending",
        ThumbStatus::Ready => "ready",
        ThumbStatus::Failed => "failed",
        ThumbStatus::Unsupported => "unsupported",
    }
}
