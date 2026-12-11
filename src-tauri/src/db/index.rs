// 职责：读取扫描快照，并分批提交已验证的位置与探测记录。
// 输入：扫描工作线程整理的纯数据；不在事务内访问文件。
// 输出：已提交的批次与可用于保守重绑的历史位置。
use std::{sync::Arc, thread, time::Duration};

use rusqlite::{params, Connection, TransactionBehavior};

use crate::{
    cancel::CancelToken,
    media::{fingerprint::Stamp, probe::ProbeResult, THUMB_COMMIT_BATCH},
    models::{IpcError, MediaType, ThumbStatus},
};

use super::{cards::media_type_key, AppDb, DbError};

pub(crate) struct Indexed {
    pub id: String,
    pub path_key: String,
    pub rel_path: String,
    pub root_id: String,
    pub stamp: Stamp,
    pub file_created: Option<i64>,
    pub fingerprint: String,
    pub missing: bool,
    pub thumb_pending: bool,
    audio_thumb_missing: bool,
    still_thumb_retry: bool,
    still_thumb_key: Option<String>,
}

impl Indexed {
    pub(crate) fn should_retry_thumb(&self, tools: &crate::media::probe::MediaTools) -> bool {
        if self.still_thumb_retry {
            true
        } else if self.audio_thumb_missing {
            tools.can_render_audio()
        } else {
            self.thumb_pending && tools.available()
        }
    }
}

#[derive(Clone)]
pub(crate) struct Location {
    pub path_key: String,
    pub rel_path: String,
    pub file_name: String,
    pub stamp: Stamp,
    pub file_created: Option<i64>,
}

pub(crate) struct IndexEntry {
    pub id: String,
    pub location: Location,
    pub fingerprint: String,
    pub new_asset: bool,
    pub metadata: Option<(MediaType, String, ProbeResult)>,
}

pub(crate) fn check_cancel(cancel: &CancelToken) -> Result<(), IpcError> {
    if cancel.is_cancelled() {
        Err(IpcError::new("cancelled", "Scan was cancelled"))
    } else {
        Ok(())
    }
}

impl AppDb {
    pub(crate) fn scan_snapshot(&self) -> Result<Vec<Indexed>, IpcError> {
        let mut history: Vec<Indexed> = self.read(|conn| {
            // An unlocated restored asset with rights or a badge can reclaim its identity
            // only if there is no competing identity for the same content in this database.
            let mut stmt = conn.prepare("SELECT a.asset_id, l.path_key, l.root_id, a.size_bytes,
                l.file_mtime, a.fingerprint, l.missing, coalesce(m.thumb_status = 'pending', 1), l.rel_path,
                coalesce(m.media_type = 'audio' AND m.thumb_status IN ('unsupported', 'pending'), 0),
                (lower(substr(l.rel_path, -4)) IN ('.psd','.exr') AND
                 (coalesce(m.media_type,'') != 'image' OR coalesce(m.ext,'') NOT IN ('psd','exr') OR
                  m.thumb_status IN ('pending','unsupported') OR
                  (m.thumb_status = 'ready' AND length(coalesce(m.thumb_rel_path,'')) != 72))),
                 CASE WHEN m.ext IN ('psd','exr') AND m.thumb_status='ready' AND length(m.thumb_rel_path)=72
                      THEN m.thumb_rel_path END, l.file_created
                FROM locations l JOIN assets a USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
                 UNION ALL
                 SELECT a.asset_id, '', '', a.size_bytes, 0, a.fingerprint, 1, 1, '', 0, 0, NULL, NULL
                 FROM assets a
                 WHERE (a.copyright_status IS NOT NULL OR EXISTS (SELECT 1 FROM asset_rights x WHERE x.asset_id=a.asset_id))
                    AND NOT EXISTS (SELECT 1 FROM locations l WHERE l.asset_id=a.asset_id)
                   AND NOT EXISTS (SELECT 1 FROM assets other WHERE other.size_bytes=a.size_bytes
                       AND other.fingerprint=a.fingerprint AND other.asset_id!=a.asset_id)")?;
            let rows = stmt.query_map([], |r| Ok(Indexed {
                id: r.get(0)?, path_key: r.get(1)?, root_id: r.get(2)?,
                stamp: Stamp { size: r.get(3)?, mtime: r.get(4)? }, fingerprint: r.get(5)?,
                missing: r.get(6)?, thumb_pending: r.get(7)?, rel_path: r.get(8)?,
                audio_thumb_missing: r.get(9)?, still_thumb_retry: r.get(10)?, still_thumb_key: r.get(11)?, file_created: r.get(12)?,
            }))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?;
        if history.iter().any(|row| row.still_thumb_key.is_some()) {
            let cache = self
                .path()
                .parent()
                .and_then(|data| crate::media::proxy_cache::ProxyCache::for_scan(data).ok());
            for row in &mut history {
                if let Some(key) = row.still_thumb_key.take() {
                    row.still_thumb_retry = cache
                        .as_ref()
                        .and_then(|cache| cache.open_still_thumb(&key))
                        .is_none();
                }
            }
        }
        Ok(history)
    }

    // Deleting the parent cascades through location, notes/FTS, labels, media and rights.
    pub(crate) fn remove_ignored(
        &self,
        root_id: &str,
        ids: &[String],
        cancel: &CancelToken,
    ) -> Result<u32, IpcError> {
        let mut count = 0u32;
        for batch in ids.chunks(THUMB_COMMIT_BATCH) {
            let batch = Arc::new(batch.to_vec());
            let root_id = root_id.to_owned();
            count = count.saturating_add(self.write_scan(cancel, move |conn| {
                let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let mut changed = 0;
                {
                    let mut stmt = txn.prepare_cached(
                        "DELETE FROM assets WHERE asset_id=?1 AND EXISTS (
                             SELECT 1 FROM locations WHERE asset_id=?1 AND root_id=?2
                         )",
                    )?;
                    for id in batch.iter() {
                        changed += stmt.execute(params![id, root_id])? as u32;
                    }
                }
                txn.commit()?;
                Ok(changed)
            })?);
        }
        Ok(count)
    }

    pub(crate) fn mark_missing(
        &self,
        ids: &[String],
        cancel: &CancelToken,
    ) -> Result<u32, IpcError> {
        let mut count = 0u32;
        for batch in ids.chunks(THUMB_COMMIT_BATCH) {
            let batch = Arc::new(batch.to_vec());
            count = count.saturating_add(self.write_scan(cancel, move |conn| {
                let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let mut changed = 0;
                {
                    let mut stmt = txn.prepare_cached(
                        "UPDATE locations SET missing=1 WHERE asset_id=?1 AND missing=0",
                    )?;
                    for id in batch.iter() {
                        changed += stmt.execute([id])? as u32;
                    }
                }
                txn.commit()?;
                Ok(changed)
            })?);
        }
        Ok(count)
    }

    pub(crate) fn commit_index(
        &self,
        root_id: &str,
        entries: Arc<Vec<IndexEntry>>,
        device_id: &str,
        now: i64,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        // Count actual SQL row mutations, not only logical assets (up to 3 rows each).
        assert!(entries.len() <= THUMB_COMMIT_BATCH / 3);
        let root_id = root_id.to_owned();
        let device_id = device_id.to_owned();
        self.write_scan(cancel, move |conn| {
            let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for entry in entries.iter() {
                let loc = &entry.location;
                if entry.new_asset {
                    txn.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                        VALUES(?1,?2,?3,?4,?5)", params![entry.id, loc.stamp.size, entry.fingerprint, now, device_id])?;
                }
                txn.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing,file_created)
                    VALUES(?1,?2,?3,?4,?5,?6,0,?7) ON CONFLICT(asset_id) DO UPDATE SET
                    root_id=excluded.root_id, rel_path=excluded.rel_path, file_name=excluded.file_name,
                    file_mtime=excluded.file_mtime, path_key=excluded.path_key, missing=0, file_created=excluded.file_created",
                    params![entry.id, root_id, loc.rel_path, loc.file_name, loc.stamp.mtime, loc.path_key, loc.file_created])?;
                if let Some((kind, ext, m)) = &entry.metadata {
                    txn.execute("INSERT INTO media_meta(asset_id,media_type,ext,width,height,duration_ms,video_codec,
                        thumb_status,thumb_rel_path,indexed_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                        ON CONFLICT(asset_id) DO UPDATE SET media_type=excluded.media_type, ext=excluded.ext,
                        width=excluded.width, height=excluded.height, duration_ms=excluded.duration_ms,
                        video_codec=excluded.video_codec, thumb_status=excluded.thumb_status,
                        thumb_rel_path=excluded.thumb_rel_path, indexed_at=excluded.indexed_at",
                        params![entry.id, media_type_key(*kind), ext, m.width, m.height, m.duration_ms,
                            m.video_codec, status_key(m.thumb_status), m.thumb_rel_path, now])?;
                } else {
                    // Restored assets are rebound without a probe; queue their first probe.
                    let (kind, ext) = crate::media::probe::classify(std::path::Path::new(&loc.file_name));
                    txn.execute("INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at)
                        VALUES(?1,?2,?3,'pending',?4) ON CONFLICT(asset_id) DO NOTHING",
                        params![entry.id, media_type_key(kind), ext, now])?;
                }
            }
            txn.commit()
        })
    }

    pub(super) fn write_scan<F, T>(&self, cancel: &CancelToken, job: F) -> Result<T, IpcError>
    where
        F: Fn(&mut Connection) -> rusqlite::Result<T> + Send + Sync + 'static,
        T: Send + 'static,
    {
        let job = Arc::new(job);
        loop {
            check_cancel(cancel)?;
            let attempt = Arc::clone(&job);
            match self.writer().try_execute(move |conn| attempt(conn)) {
                Err(DbError::QueueFull) => thread::sleep(Duration::from_millis(25)),
                result => return Ok(result?),
            }
        }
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
