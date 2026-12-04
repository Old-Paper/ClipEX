// 职责：仅凭安全的目录枚举创建首阶段素材索引。
// 输入：挂载根 UUID、后台复核选项及取消令牌。
// 输出：分批持久化的待补齐素材和扫描摘要；不读取文件内容。
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, TryLockError},
    thread,
    time::Duration,
};

use uuid::Uuid;

use crate::{
    cancel::CancelToken,
    db::{
        fast_index::{FastEntry, FastPrior, FAST_BATCH},
        index::{check_cancel, Location},
        notes::unix_ms,
        MediaRoot,
    },
    folders::paths::PinnedDir,
    models::{IpcError, ScanSummary},
    state::AppState,
};

use super::{ignore_rules::ignored_at, live_index::Retry, paths::path_key, probe::classify};

#[path = "fast_index_walk.rs"]
mod fast_index_walk;

pub fn scan_root_fast(
    state: &AppState,
    root_id: &str,
    force_rehash: bool,
    cancel: &CancelToken,
) -> Result<ScanSummary, IpcError> {
    let _slot = loop {
        check_cancel(cancel)?;
        match state.scan_slot.try_lock() {
            Ok(slot) => break slot,
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
            Err(TryLockError::Poisoned(_)) => {
                return Err(IpcError::new(
                    "scan_unavailable",
                    "The scan lock is not available",
                ));
            }
        }
    };
    let mount = state
        .db
        .get_root(root_id)?
        .ok_or_else(|| IpcError::new("root_not_found", "Unknown mounted root"))?;
    scan_locked(state, &mount, force_rehash, false, cancel)
}

pub(super) fn reconcile_root(
    state: &AppState,
    root: &Path,
    cancel: &CancelToken,
) -> Result<Option<String>, Retry> {
    let Ok(key) = path_key(root) else {
        return Ok(None);
    };
    let _slot = state.scan_slot.try_lock().map_err(|_| Retry::Busy)?;
    let mounts = state.db.mounted_roots().map_err(|_| Retry::Busy)?;
    let Some(mount) = mounts.into_iter().find(|mount| mount.path_key == key) else {
        return Ok(None);
    };
    let summary = scan_locked(state, &mount, false, true, cancel).map_err(|_| Retry::File)?;
    if !summary.complete {
        return Err(Retry::File);
    }
    Ok(Some(mount.root_id))
}

fn scan_locked(
    state: &AppState,
    mount: &MediaRoot,
    force_rehash: bool,
    reconcile_live: bool,
    cancel: &CancelToken,
) -> Result<ScanSummary, IpcError> {
    let root = PinnedDir::root(mount, &state.data_dir)?;
    let root_id = &mount.root_id;
    let mut scan = FastScan {
        state,
        mount,
        cancel,
        force_rehash,
        reconcile_live,
        prior: state.db.fast_prior(root_id)?,
        seen: HashSet::new(),
        summary: ScanSummary::default(),
        batch: Vec::with_capacity(FAST_BATCH),
        queued: Vec::new(),
        rebind: Vec::new(),
    };
    let sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    fast_index_walk::walk(&root, sidecars, cancel, &mut scan)?;
    scan.flush()?;
    check_cancel(cancel)?;
    scan.summary.complete = scan.summary.deferred == 0;
    if scan.summary.complete {
        let mut pending = Vec::new();
        for old in scan.prior.into_values() {
            check_cancel(cancel)?;
            if reconcile_live {
                match fast_index_walk::confirm_unseen(&root, &old.rel, sidecars) {
                    Ok(Some(hidden)) => pending.push((old.id, hidden)),
                    Ok(None) | Err(_) => scan.summary.deferred += 1,
                }
            } else {
                let path = root.path.join(&old.rel);
                let hidden = crate::folders::paths::relative(&old.rel).is_err()
                    || ignored_at(&path, false, sidecars, &root.path);
                pending.push((old.id, hidden));
            }
        }
        scan.summary.complete = scan.summary.deferred == 0;
        if scan.summary.complete {
            scan.summary.marked_missing += state.db.fast_mark_missing(root_id, &pending, cancel)?;
            state.db.allow_fast_rebind(root_id, &scan.rebind, cancel)?;
        }
    }
    for id in scan.queued {
        state.enrichment.enqueue(id);
    }
    Ok(scan.summary)
}

struct FastScan<'a> {
    state: &'a AppState,
    mount: &'a MediaRoot,
    cancel: &'a CancelToken,
    force_rehash: bool,
    reconcile_live: bool,
    prior: HashMap<String, FastPrior>,
    seen: HashSet<String>,
    summary: ScanSummary,
    batch: Vec<FastEntry>,
    queued: Vec<String>,
    rebind: Vec<String>,
}

impl FastScan<'_> {
    fn observe(&mut self, location: Location) -> Result<(), IpcError> {
        if !self.seen.insert(location.path_key.clone()) {
            self.summary.deferred += 1;
            return Ok(());
        }
        self.summary.files_seen += 1;
        let old = self.prior.remove(&location.path_key);
        let same = old.as_ref().filter(|old| {
            old.stamp == location.stamp
                && !matches!((old.created, location.file_created), (Some(a), Some(b)) if a != b)
        });
        if let Some(same) = same {
            self.summary.unchanged += 1;
            if same.pending {
                if !same.rebind_eligible {
                    self.rebind.push(same.id.clone());
                }
                if !self.force_rehash {
                    self.summary.thumbs_pending += 1;
                    self.queued.push(same.id.clone());
                }
            }
            if !self.force_rehash
                && same.rel == location.rel_path
                && same.created == location.file_created
            {
                return Ok(());
            }
        }
        let refresh = self.reconcile_live && old.is_some() && same.is_none();
        let new_asset = same.is_none() && !refresh;
        let enqueue = new_asset || refresh || self.force_rehash;
        let id = same
            .or_else(|| old.as_ref().filter(|_| refresh))
            .map(|row| row.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let old_id = if new_asset {
            old.map(|row| row.id)
        } else {
            None
        };
        let (kind, ext) = classify(Path::new(&location.file_name));
        self.batch.push(FastEntry {
            id,
            old_id,
            new_asset,
            enqueue,
            refresh,
            location,
            kind,
            ext,
        });
        if self.batch.len() == FAST_BATCH {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), IpcError> {
        if self.batch.is_empty() {
            return Ok(());
        }
        let entries = Arc::new(std::mem::replace(
            &mut self.batch,
            Vec::with_capacity(FAST_BATCH),
        ));
        self.state.db.commit_fast(
            &self.mount.root_id,
            &self.mount.path_key,
            Arc::clone(&entries),
            &self.state.device_id,
            unix_ms(),
            self.cancel,
        )?;
        for entry in entries.iter() {
            self.summary.indexed += u32::from(entry.new_asset);
            self.summary.marked_missing += u32::from(entry.old_id.is_some());
            if entry.new_asset {
                self.rebind.push(entry.id.clone());
                if let Some(old) = &entry.old_id {
                    self.rebind.push(old.clone());
                }
            }
            if entry.enqueue {
                self.summary.thumbs_pending += 1;
                self.queued.push(entry.id.clone());
            }
        }
        Ok(())
    }
}
