// 职责：为新到达的普通文件提交单条媒体索引，不执行缺失或重绑推断。
// 输入：挂载库内的最终文件路径、扫描锁、资源守护及既有索引。
// 输出：已提交的局部元数据事件，或供有界队列处理的重试分类。
use std::{fs, path::Path, sync::Arc};

use rusqlite::{params, OptionalExtension};

use crate::{
    cancel::CancelToken,
    db::{index::IndexEntry, notes::unix_ms},
    folders::paths::{relative as validate_relative, PinnedDir},
    models::{MediaType, ThumbStatus},
    state::AppState,
};

use super::{
    fingerprint::{current_version, fingerprint, Stamp},
    live_events::MediaMetadataUpdate,
    paths::{is_reparse_point, path_key},
    probe::{classify, probe, MediaTools, ProbeResult, MAX_WAVEFORM_SECONDS},
    walk::{ignore, ignore_live_path, observe, pin_leaf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Retry {
    Busy,
    File,
}

type Outcome = Result<Option<(MediaMetadataUpdate, bool)>, Retry>;

pub(super) fn index(state: &AppState, path: &Path) -> Outcome {
    index_with(state, path, |path, id, kind, ext, cancel| {
        let tools = if matches!(kind, MediaType::Audio | MediaType::Video) {
            MediaTools::discover(state.sidecar_dir.as_deref(), cancel)
        } else {
            MediaTools::default()
        };
        probe(
            path,
            id,
            &state.data_dir.join("thumbs"),
            kind,
            ext,
            &tools,
            cancel,
        )
    })
}

fn index_with(
    state: &AppState,
    path: &Path,
    probe_file: impl FnOnce(&Path, &str, MediaType, &str, &CancelToken) -> ProbeResult,
) -> Outcome {
    let Ok(key) = path_key(path) else {
        return Ok(None);
    };
    let ignore_sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if ignore_live_path(path, ignore_sidecars) {
        return Ok(None);
    }
    let work = state.guard.begin_work().map_err(|_| Retry::Busy)?;
    let _scan = state.scan_slot.try_lock().map_err(|_| Retry::Busy)?;
    let cancel = &work.cancel;
    let roots = state.db.mounted_roots().map_err(|_| Retry::Busy)?;
    let Some(root) = roots.into_iter().find(|root| {
        key.strip_prefix(&root.path_key).is_some_and(|suffix| {
            !suffix.is_empty() && (root.path_key.ends_with('/') || suffix.starts_with('/'))
        })
    }) else {
        return Ok(None);
    };
    let root_display = Path::new(&root.display_path);
    // Matching keys establish the prefix despite Windows drive-prefix and case variants.
    let mut remaining = path.components();
    for _ in root_display.components() {
        remaining.next();
    }
    let relative = remaining.as_path();
    let Some(leaf_name) = relative.file_name().and_then(|value| value.to_str()) else {
        return Ok(None);
    };
    let relative_text = relative
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    if validate_relative(&relative_text).is_err() {
        return Ok(None);
    }
    let mut dir = match PinnedDir::root(&root, &state.data_dir) {
        Ok(dir) => dir,
        Err(err) if err.code == "io_error" => return Err(Retry::File),
        Err(_) => return Ok(None),
    };
    let root_path = dir.path.clone();
    if let Some((parent, _)) = relative_text.rsplit_once('/') {
        for component in parent.split('/') {
            match dir.child(component, false) {
                Ok(()) => {}
                Err(err) if err.code == "io_error" => return Err(Retry::File),
                Err(_) => return Ok(None),
            }
        }
    }
    let source = dir.path.join(leaf_name);
    let inspect = |meta: &fs::Metadata| {
        meta.is_file() && !is_reparse_point(meta) && !ignore(leaf_name, meta, ignore_sidecars)
    };
    if !inspect(&source.symlink_metadata().map_err(|_| Retry::File)?) {
        return Ok(None);
    }
    // A Windows read-only share keeps the source immutable and non-replaceable during probing.
    let leaf = pin_leaf(&source).map_err(|_| Retry::File)?;
    let meta = leaf.metadata().map_err(|_| Retry::File)?;
    if !inspect(&meta) {
        return Ok(None);
    }
    let obs = observe(&root_path, &source, &meta).map_err(|_| Retry::File)?;
    if obs.location.path_key != key {
        return Ok(None);
    }
    let old = indexed_at_path(state, &root.root_id, &key)?;
    let (digest, version) = fingerprint(&obs.path, obs.location.stamp).map_err(|_| Retry::File)?;
    if let Some(old) = &old {
        // An unrelated replacement belongs to full scan reconciliation, not a live-path upsert.
        if old.digest != digest || old.stamp.size != obs.location.stamp.size {
            return Ok(None);
        }
        if !old.pending && old.stamp == obs.location.stamp && old.rel_path == obs.location.rel_path
        {
            return Ok(None);
        }
    }
    if cancel.is_cancelled() {
        return Err(Retry::Busy);
    }
    let inserted = old.is_none();
    let prior_duration = old.as_ref().and_then(|old| old.duration_ms);
    let id = old.map_or_else(|| uuid::Uuid::new_v4().to_string(), |old| old.id);
    let (kind, ext) = classify(&obs.path);
    let mut result = probe_file(&obs.path, &id, kind, &ext, cancel);
    if cancel.is_cancelled() {
        return Err(Retry::Busy);
    }
    if current_version(&obs.path).map_err(|_| Retry::File)? != version {
        return Err(Retry::File);
    }
    result.duration_ms = result.duration_ms.or(prior_duration);
    let retry_probe = kind == MediaType::Audio
        && result.thumb_status == ThumbStatus::Failed
        && !result
            .duration_ms
            .is_some_and(|ms| ms > MAX_WAVEFORM_SECONDS * 1000);
    if retry_probe {
        if !inserted && result.duration_ms == prior_duration {
            return Err(Retry::File);
        }
        result.thumb_status = ThumbStatus::Pending;
    }
    let now = unix_ms();
    let event = MediaMetadataUpdate {
        asset_id: id.clone(),
        root_id: root.root_id.clone(),
        rel_path: obs.location.rel_path.clone(),
        media_type: kind,
        duration_ms: result.duration_ms,
        width: result.width,
        height: result.height,
        thumb_status: result.thumb_status,
        thumb_rel_path: result.thumb_rel_path.clone(),
        indexed_at: now,
        inserted,
    };
    let entry = IndexEntry {
        id,
        location: obs.location,
        fingerprint: digest,
        new_asset: inserted,
        metadata: Some((kind, ext, result)),
    };
    state
        .db
        .commit_index(
            &root.root_id,
            Arc::new(vec![entry]),
            &state.device_id,
            now,
            cancel,
        )
        .map_err(|_| Retry::Busy)?;
    drop(leaf);
    drop(dir);
    state.hooks.on_asset_indexed(&event.asset_id, cancel);
    Ok(Some((event, retry_probe)))
}

struct IndexedPath {
    id: String,
    digest: String,
    stamp: Stamp,
    rel_path: String,
    duration_ms: Option<i64>,
    pending: bool,
}

fn indexed_at_path(
    state: &AppState,
    root_id: &str,
    key: &str,
) -> Result<Option<IndexedPath>, Retry> {
    state
        .db
        .read(|conn| {
            Ok(conn
                .query_row(
                    "SELECT asset_id, fingerprint, size_bytes, file_mtime, rel_path, duration_ms,
                    coalesce(thumb_status='pending',1) OR coalesce(media_type='audio'
                    AND thumb_status='failed' AND coalesce(duration_ms,0)<=?3,0)
               FROM locations JOIN assets USING(asset_id) LEFT JOIN media_meta USING(asset_id)
              WHERE root_id=?1 AND path_key=?2 AND missing=0",
                    params![root_id, key, MAX_WAVEFORM_SECONDS * 1000],
                    |row| {
                        Ok(IndexedPath {
                            id: row.get(0)?,
                            digest: row.get(1)?,
                            stamp: Stamp {
                                size: row.get(2)?,
                                mtime: row.get(3)?,
                            },
                            rel_path: row.get(4)?,
                            duration_ms: row.get(5)?,
                            pending: row.get(6)?,
                        })
                    },
                )
                .optional()?)
        })
        .map_err(|_| Retry::Busy)
}

#[cfg(test)]
#[path = "live_index_tests.rs"]
mod tests;
