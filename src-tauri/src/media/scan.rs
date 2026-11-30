// 职责：串行执行增量扫描、收集完整候选集并提交索引批次。
// 输入：应用状态、挂载根 UUID、强制复核选项及取消令牌。
// 输出：含完整性、重绑、指纹和缩略图计数的扫描摘要。
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use uuid::Uuid;

use crate::{
    cancel::CancelToken,
    db::index::{check_cancel, IndexEntry},
    models::{IpcError, ScanSummary},
    state::AppState,
};

use super::{
    fingerprint::{current_version, fingerprint, FileVersion},
    paths::{current_root, reject_private_overlap, resolve_current_file},
    probe::{classify, probe, MediaTools},
    reconcile::{ignored_candidates, Reconcile},
    scan_batch::{account_thumb, flush, flush_if_full},
    walk::{walk, Observation},
    THUMB_CONCURRENCY_INIT,
};

struct Candidate {
    obs: Observation,
    digest: String,
    version: FileVersion,
}

impl Candidate {
    fn content(&self) -> (i64, &str) {
        (self.obs.location.stamp.size, &self.digest)
    }
}

pub(super) fn scan_index(
    state: &AppState,
    root_id: &str,
    force_rehash: bool,
    cancel: &CancelToken,
) -> Result<ScanSummary, IpcError> {
    debug_assert_eq!(THUMB_CONCURRENCY_INIT, 1);
    // The one slot covers enumeration 鈫?reconciliation 鈫?commit across every root.
    let _slot = state
        .scan_slot
        .try_lock()
        .map_err(|_| IpcError::new("scan_busy", "A scan is already running"))?;
    check_cancel(cancel)?;
    let mount = state
        .db
        .get_root(root_id)?
        .ok_or_else(|| IpcError::new("root_not_found", "Unknown mounted root"))?;
    let root = current_root(&mount.display_path, &mount.path_key)?;
    reject_private_overlap(&root, &state.data_dir)?;
    let tools = MediaTools::discover(state.sidecar_dir.as_deref(), cancel);
    let ignore_sidecar_files = state.settings.read().unwrap().ignore_sidecar_files;
    let (observations, deferred) = walk(&root, ignore_sidecar_files, cancel)?;
    let mut history = state.db.scan_snapshot()?;
    let ignored = ignored_candidates(&history, root_id, &root, ignore_sidecar_files);
    if !ignored.is_empty() {
        current_root(&mount.display_path, &mount.path_key)?;
    }
    let removed_ignored = state.db.remove_ignored(root_id, &ignored, cancel)?;
    let ignored: HashSet<_> = ignored.iter().map(String::as_str).collect();
    history.retain(|row| !ignored.contains(row.id.as_str()));
    let live_paths: HashMap<_, _> = history
        .iter()
        .filter(|r| r.root_id == mount.root_id && !r.missing)
        .map(|r| (r.path_key.as_str(), r))
        .collect();
    let mut lost: HashSet<&str> = live_paths
        .values()
        .filter(|r| !observations.contains_key(&r.path_key))
        .map(|r| r.id.as_str())
        .collect();
    let mut summary = ScanSummary {
        files_seen: observations.len().try_into().unwrap_or(u32::MAX),
        deferred,
        removed_ignored,
        ffmpeg_available: tools.available(),
        ..ScanSummary::default()
    };
    let mut candidates = Vec::new();
    let mut refreshes = Vec::new();
    for (key, obs) in observations {
        check_cancel(cancel)?;
        let old = live_paths.get(key.as_str()).copied();
        if let Some(old) = old.filter(|old| !force_rehash && old.stamp == obs.location.stamp) {
            summary.unchanged += 1;
            let retry_thumb = old.should_retry_thumb(&tools);
            summary.thumbs_pending += u32::from(old.thumb_pending && !retry_thumb);
            if retry_thumb
                || old.rel_path != obs.location.rel_path
                || old.file_created != obs.location.file_created
            {
                refreshes.push((old, obs, retry_thumb));
            }
            continue;
        }
        match fingerprint(&obs.path, obs.location.stamp) {
            Ok((digest, version)) => {
                summary.files_hashed += 1;
                if let Some(row) = old.filter(|row| {
                    row.fingerprint != digest || row.stamp.size != obs.location.stamp.size
                }) {
                    lost.insert(row.id.as_str());
                }
                candidates.push(Candidate {
                    obs,
                    digest,
                    version,
                });
            }
            Err(_) => summary.deferred += 1,
        }
    }
    check_cancel(cancel)?;
    current_root(&mount.display_path, &mount.path_key)?;
    let plan = Reconcile::new(
        history.iter(),
        &lost,
        ignore_sidecar_files,
        candidates
            .iter()
            .filter(|c| {
                !live_paths
                    .get(c.obs.location.path_key.as_str())
                    .is_some_and(|r| !lost.contains(r.id.as_str()))
            })
            .map(Candidate::content),
    );
    summary.complete = summary.deferred == 0;
    if summary.complete {
        summary.marked_missing = state.db.mark_missing(&plan.missing_ids, cancel)?;
    }
    let mut batch = Vec::new();
    for candidate in &candidates {
        check_cancel(cancel)?;
        let old = live_paths
            .get(candidate.obs.location.path_key.as_str())
            .copied();
        let same = old.filter(|r| !lost.contains(r.id.as_str()));
        // Do not create a new UUID prematurely if an unseen old file might be its match.
        if !summary.complete && same.is_none() {
            summary.deferred += 1;
            continue;
        }
        let (rebind, ambiguous) = if summary.complete && same.is_none() {
            plan.pick(candidate.content())
        } else {
            (None, false)
        };
        if ambiguous {
            summary.ambiguous += 1;
        }
        let existing = same.or(rebind);
        let id = existing.map_or_else(|| Uuid::new_v4().to_string(), |old| old.id.clone());
        if let Some(entry) = prepare(
            state,
            &root,
            &candidate.obs,
            &candidate.version,
            &tools,
            cancel,
            id,
            &candidate.digest,
            existing.is_none(),
            rebind.is_none(),
        )? {
            if let Some(row) = rebind {
                summary.rebound += 1;
                summary.thumbs_pending += u32::from(row.thumb_pending);
            }
            account_thumb(&mut summary, &entry);
            batch.push(entry);
            flush_if_full(state, root_id, &mut batch, &mut summary, cancel)?;
        } else {
            summary.deferred += 1;
        }
    }
    for (old, obs, retry_thumb) in refreshes {
        check_cancel(cancel)?;
        let Ok(version) = current_version(&obs.path) else {
            summary.deferred += 1;
            continue;
        };
        if version.stamp != obs.location.stamp {
            summary.deferred += 1;
            continue;
        }
        if let Some(entry) = prepare(
            state,
            &root,
            &obs,
            &version,
            &tools,
            cancel,
            old.id.clone(),
            &old.fingerprint,
            false,
            retry_thumb,
        )? {
            account_thumb(&mut summary, &entry);
            batch.push(entry);
            flush_if_full(state, root_id, &mut batch, &mut summary, cancel)?;
        } else {
            summary.deferred += 1;
        }
    }
    flush(state, root_id, &mut batch, &mut summary, cancel)?;
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    state: &AppState,
    root: &Path,
    obs: &Observation,
    version: &FileVersion,
    tools: &MediaTools,
    cancel: &CancelToken,
    id: String,
    digest: &str,
    new_asset: bool,
    probe_needed: bool,
) -> Result<Option<IndexEntry>, IpcError> {
    let relative = Path::new(&obs.location.rel_path);
    let stable = || {
        resolve_current_file(root, relative)
            .and_then(|path| Ok(current_version(&path)?))
            .is_ok_and(|current| &current == version)
    };
    if !stable() {
        return Ok(None);
    }
    let metadata = probe_needed.then(|| {
        let (kind, ext) = classify(&obs.path);
        let result = probe(
            &obs.path,
            &id,
            &state.data_dir.join("thumbs"),
            kind,
            &ext,
            tools,
            cancel,
        );
        (kind, ext, result)
    });
    check_cancel(cancel)?;
    if !stable() {
        return Ok(None);
    }
    Ok(Some(IndexEntry {
        id,
        location: obs.location.clone(),
        fingerprint: digest.into(),
        new_asset,
        metadata,
    }))
}
