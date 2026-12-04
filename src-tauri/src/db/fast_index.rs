// 职责：在短事务内提交基本素材行并保留未验证替换之前的历史身份。
// 输入：已验证根内的目录枚举、上次在线位置快照与取消令牌。
// 输出：待补齐 UUID、有界写入批次及缺失计数；不访问原件。
use std::{collections::HashMap, sync::Arc};

use rusqlite::{params, TransactionBehavior};

use super::{cards::media_type_key, enrichment::PENDING_FINGERPRINT, index::Location, AppDb};
use crate::{
    cancel::CancelToken,
    media::fingerprint::Stamp,
    models::{IpcError, MediaType},
};

pub(crate) const FAST_BATCH: usize = 500;

pub(crate) struct FastPrior {
    pub id: String,
    pub rel: String,
    pub stamp: Stamp,
    pub created: Option<i64>,
    pub pending: bool,
    pub rebind_eligible: bool,
}

pub(crate) struct FastEntry {
    pub id: String,
    pub old_id: Option<String>,
    pub new_asset: bool,
    pub enqueue: bool,
    pub refresh: bool,
    pub location: Location,
    pub kind: MediaType,
    pub ext: String,
}

impl AppDb {
    pub(crate) fn fast_prior(&self, root: &str) -> Result<HashMap<String, FastPrior>, IpcError> {
        Ok(self.read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT l.path_key,l.asset_id,l.rel_path,a.size_bytes,l.file_mtime,l.file_created,
                        coalesce(m.thumb_status='pending',1), l.fast_rebind_state=1
                   FROM locations l JOIN assets a USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
                  WHERE l.root_id=?1 AND l.missing=0",
            )?;
            let rows = stmt.query_map([root], |r| {
                Ok((r.get(0)?, FastPrior {
                    id: r.get(1)?, rel: r.get(2)?,
                    stamp: Stamp { size: r.get(3)?, mtime: r.get(4)? },
                    created: r.get(5)?, pending: r.get(6)?, rebind_eligible: r.get(7)?,
                }))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?)
    }

    pub(crate) fn commit_fast(
        &self,
        root: &str,
        expected_root_key: &str,
        entries: Arc<Vec<FastEntry>>,
        device: &str,
        now: i64,
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        assert!(entries.len() <= FAST_BATCH);
        let (root, expected_root_key, device) = (
            root.to_owned(),
            expected_root_key.to_owned(),
            device.to_owned(),
        );
        self.write_scan(cancel, move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let valid: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM roots WHERE root_id=?1 AND path_key=?2)",
                params![root, expected_root_key], |r| r.get(0),
            )?;
            if !valid {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            for entry in entries.iter() {
                let loc = &entry.location;
                if let Some(old) = &entry.old_id {
                    let changed = tx.prepare_cached("UPDATE locations SET missing=1,fast_rebind_state=0
                        WHERE asset_id=?1 AND root_id=?2 AND path_key=?3 AND missing=0")?
                        .execute(params![old, root, loc.path_key])?;
                    if changed != 1 {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                }
                if entry.new_asset {
                    tx.prepare_cached("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                        VALUES(?1,?2,?3,?4,?5)")?
                        .execute(params![entry.id, loc.stamp.size, PENDING_FINGERPRINT, now, device])?;
                    tx.prepare_cached("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing,file_created)
                        VALUES(?1,?2,?3,?4,?5,?6,0,?7)")?
                        .execute(params![entry.id, root, loc.rel_path, loc.file_name, loc.stamp.mtime, loc.path_key, loc.file_created])?;
                } else if entry.refresh {
                    super::live_index::refresh_existing(&tx, &root, &entry.id, &loc.path_key,
                        loc, entry.kind, &entry.ext, now)?;
                    continue;
                } else {
                    let changed = tx.prepare_cached("UPDATE locations SET rel_path=?1,file_name=?2,
                        file_created=coalesce(?3,file_created)
                        WHERE asset_id=?4 AND root_id=?5 AND path_key=?6 AND file_mtime=?7 AND missing=0")?
                        .execute(params![loc.rel_path, loc.file_name, loc.file_created, entry.id, root, loc.path_key, loc.stamp.mtime])?;
                    if changed != 1 {
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                }
                if entry.enqueue {
                    tx.prepare_cached("INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at)
                        VALUES(?1,?2,?3,'pending',?4) ON CONFLICT(asset_id) DO UPDATE SET
                        thumb_status='pending',indexed_at=max(media_meta.indexed_at+1,excluded.indexed_at)")?
                        .execute(params![entry.id, media_type_key(entry.kind), entry.ext, now])?;
                }
            }
            tx.commit()
        })
    }

    pub(crate) fn fast_mark_missing(
        &self,
        root: &str,
        ids: &[(String, bool)],
        cancel: &CancelToken,
    ) -> Result<u32, IpcError> {
        let mut count = 0;
        for ids in ids.chunks(FAST_BATCH) {
            let (root, ids) = (root.to_owned(), ids.to_vec());
            count += self.write_scan(cancel, move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let changed = {
                    let mut stmt = tx.prepare_cached(
                        "UPDATE locations SET missing=1,fast_rebind_state=?3
                        WHERE asset_id=?1 AND root_id=?2 AND missing=0",
                    )?;
                    let mut changed = 0;
                    for (id, hidden) in &ids {
                        changed +=
                            stmt.execute(params![id, root, if *hidden { 2 } else { 1 }])? as u32;
                    }
                    changed
                };
                tx.commit()?;
                Ok(changed)
            })?;
        }
        Ok(count)
    }

    pub(crate) fn allow_fast_rebind(
        &self,
        root: &str,
        ids: &[String],
        cancel: &CancelToken,
    ) -> Result<(), IpcError> {
        for ids in ids.chunks(FAST_BATCH) {
            let (root, ids) = (root.to_owned(), ids.to_vec());
            self.write_scan(cancel, move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                {
                    let mut stmt = tx.prepare_cached(
                        "UPDATE locations SET fast_rebind_state=1
                        WHERE asset_id=?1 AND root_id=?2 AND fast_rebind_state=0",
                    )?;
                    for id in &ids {
                        stmt.execute(params![id, root])?;
                    }
                }
                tx.commit()
            })?;
        }
        Ok(())
    }
}
