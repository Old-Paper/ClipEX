// 职责：事务内校验并更新实时索引位置，失效已替换的媒体派生数据。
// 输入：已挂载根、预期活动位置和已核对磁盘的新观测。
// 输出：保留用户数据的短事务更新或缺失标记，不访问文件。
use std::sync::Arc;

use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::{cards::media_type_key, enrichment::PENDING_FINGERPRINT, index::Location, AppDb};
use crate::{
    cancel::CancelToken,
    media::fingerprint::Stamp,
    models::{IpcError, MediaType},
};

pub(crate) struct LivePrior {
    pub id: String,
    pub rel: String,
    pub stamp: Stamp,
    pub created: Option<i64>,
    pub digest: String,
    pub pending: bool,
}

impl AppDb {
    pub(crate) fn live_prior(&self, root: &str, key: &str) -> Result<Option<LivePrior>, IpcError> {
        Ok(self.read(|conn| {
            Ok(conn.query_row(
                "SELECT l.asset_id,l.rel_path,a.size_bytes,l.file_mtime,l.file_created,a.fingerprint,
                        coalesce(m.thumb_status='pending',1)
                   FROM locations l JOIN assets a USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
                  WHERE l.root_id=?1 AND l.path_key=?2 AND l.missing=0",
                [root, key],
                |r| Ok(LivePrior {
                    id: r.get(0)?, rel: r.get(1)?,
                    stamp: Stamp { size: r.get(2)?, mtime: r.get(3)? },
                    created: r.get(4)?, digest: r.get(5)?, pending: r.get(6)?,
                }),
            ).optional()?)
        })?)
    }

    pub(crate) fn live_has_children(&self, root: &str, key: &str) -> Result<bool, IpcError> {
        // Lexical range for the normalized "folder/" prefix; no LIKE wildcards in path names.
        Ok(self.read(|conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM locations WHERE root_id=?1 AND missing=0
                    AND path_key>=?2 AND path_key<?3)",
                params![root, format!("{key}/"), format!("{key}0")],
                |r| r.get(0),
            )?)
        })?)
    }

    pub(crate) fn live_mark_missing(
        &self,
        root: String,
        id: String,
        key: String,
        cancel: &CancelToken,
    ) -> Result<bool, IpcError> {
        self.write_scan(cancel, move |conn| {
            // Do not qualify trash or previously moved rows for any reassignment.
            Ok(conn.execute(
                "UPDATE locations SET missing=1,fast_rebind_state=1
                  WHERE asset_id=?1 AND root_id=?2 AND path_key=?3 AND missing=0",
                params![id, root, key],
            )? == 1)
        })
    }

    pub(crate) fn commit_live_update(
        &self,
        root: String,
        id: String,
        old_key: String,
        location: Location,
        kind: MediaType,
        ext: String,
        now: i64,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        let data = Arc::new((root, id, old_key, location, ext));
        self.write_scan(cancel, move |conn| {
            let (root, id, old_key, loc, ext) = &*data;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            refresh_existing(&tx, root, id, old_key, loc, kind, ext, now)?;
            tx.commit()
        })
    }
}

pub(super) fn refresh_existing(
    tx: &Transaction<'_>,
    root: &str,
    id: &str,
    old_key: &str,
    loc: &Location,
    kind: MediaType,
    ext: &str,
    now: i64,
) -> rusqlite::Result<()> {
    let changed = tx.prepare_cached(
        "UPDATE locations SET path_key=?1,rel_path=?2,file_name=?3,file_mtime=?4,file_created=?5,
             fast_rebind_state=0 WHERE asset_id=?6 AND root_id=?7 AND path_key=?8 AND missing=0",
    )?.execute(params![loc.path_key, loc.rel_path, loc.file_name, loc.stamp.mtime,
        loc.file_created, id, root, old_key])?;
    if changed != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    tx.prepare_cached("UPDATE assets SET size_bytes=?1,fingerprint=?2 WHERE asset_id=?3")?
        .execute(params![loc.stamp.size, PENDING_FINGERPRINT, id])?;
    tx.prepare_cached(
        "INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at)
         VALUES(?1,?2,?3,'pending',?4) ON CONFLICT(asset_id) DO UPDATE SET
         media_type=excluded.media_type,ext=excluded.ext,width=NULL,height=NULL,duration_ms=NULL,
         video_codec=NULL,thumb_rel_path=NULL,thumb_status='pending',
         indexed_at=max(media_meta.indexed_at+1,excluded.indexed_at)",
    )?
    .execute(params![id, media_type_key(kind), ext, now])?;
    Ok(())
}
