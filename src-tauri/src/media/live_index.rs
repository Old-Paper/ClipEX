// 职责：为新到达的普通文件提交轻量索引，不执行重解码或缺失推断。
// 输入：挂载库内文件通知、扫描锁、设置与已提交索引。
// 输出：待补齐素材事件和 UUID；供有界通知队列重试的错误分类。
use std::{fs, path::Path, sync::Arc};

use rusqlite::OptionalExtension;

use crate::{
    db::{enrichment::PENDING_FINGERPRINT, index::IndexEntry, notes::unix_ms, MediaRoot},
    folders::paths::{relative as validate_relative, PinnedDir},
    models::ThumbStatus,
    state::AppState,
};

use super::{
    fingerprint::{created_at, Stamp},
    live_events::MediaMetadataUpdate,
    paths::{is_reparse_point, path_key},
    probe::classify,
    walk::{ignore, ignore_live_path, observe},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Retry {
    Busy,
    File,
}

pub(super) fn pinned_source(
    root: &MediaRoot,
    relative: &str,
    state: &AppState,
) -> Result<Option<(PinnedDir, std::path::PathBuf)>, crate::models::IpcError> {
    let Ok(relative) = validate_relative(relative) else {
        return Ok(None);
    };
    let mut dir = match PinnedDir::root(root, &state.data_dir) {
        Ok(dir) => dir,
        Err(err) if err.code == "io_error" => return Err(err),
        Err(_) => return Ok(None),
    };
    let root_path = dir.path.clone();
    let (parent, leaf_name) = relative.rsplit_once('/').unwrap_or(("", relative));
    if leaf_name.is_empty() {
        return Ok(None);
    }
    for component in parent.split('/').filter(|s| !s.is_empty()) {
        match dir.child(component, false) {
            Ok(()) => {}
            Err(err) if err.code == "io_error" => return Err(err),
            Err(_) => return Ok(None),
        }
    }
    let source = dir.path.join(leaf_name);
    let ignore_sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if ignore_live_path(&source, ignore_sidecars)
        || super::ignore_rules::ignored_at(&source, false, ignore_sidecars, &root_path)
    {
        return Ok(None);
    }
    Ok(Some((dir, source)))
}

pub(super) fn index(state: &AppState, path: &Path) -> Result<Option<MediaMetadataUpdate>, Retry> {
    let Ok(key) = path_key(path) else {
        return Ok(None);
    };
    let ignore_sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if ignore_live_path(path, ignore_sidecars) {
        return Ok(None);
    }
    let _scan = state.scan_slot.try_lock().map_err(|_| Retry::Busy)?;
    let cancel = crate::cancel::CancelToken::new();
    let roots = state.db.mounted_roots().map_err(|_| Retry::Busy)?;
    let Some(root) = roots.into_iter().find(|root| {
        key.strip_prefix(&root.path_key).is_some_and(|suffix| {
            !suffix.is_empty() && (root.path_key.ends_with('/') || suffix.starts_with('/'))
        })
    }) else {
        return Ok(None);
    };
    let root_display = Path::new(&root.display_path);
    let mut remaining = path.components();
    for _ in root_display.components() {
        remaining.next();
    }
    let relative = remaining
        .as_path()
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let root_path =
        super::paths::current_root(&root.display_path, &root.path_key).map_err(|_| Retry::File)?;
    let Some((_dir, source)) = pinned_source(&root, &relative, state).map_err(|_| Retry::File)?
    else {
        return Ok(None);
    };
    let meta = match fs::symlink_metadata(&source) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Retry::File),
    };
    let Some(leaf) = source.file_name().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    if !meta.is_file() || is_reparse_point(&meta) || ignore(leaf, &meta, ignore_sidecars) {
        return Ok(None);
    }
    if let Some((id, stamp, created, pending)) = indexed_at_path(state, &root.root_id, &key)? {
        // Changed/replaced paths belong to the complete-scan reconciliation rules.
        if pending
            && Stamp::from_metadata(&meta).ok() == Some(stamp)
            && created_at(&meta) == created
        {
            state.enrichment.enqueue(id);
        }
        return Ok(None);
    }
    let obs = observe(&root_path, &source, &meta).map_err(|_| Retry::File)?;
    if obs.location.path_key != key {
        return Ok(None);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let (kind, _) = classify(&source);
    let now = unix_ms();
    let event = MediaMetadataUpdate {
        asset_id: id.clone(),
        root_id: root.root_id.clone(),
        rel_path: obs.location.rel_path.clone(),
        media_type: kind,
        duration_ms: None,
        width: None,
        height: None,
        thumb_status: ThumbStatus::Pending,
        thumb_rel_path: None,
        indexed_at: now,
        inserted: true,
        replaced_asset_id: None,
    };
    let entry = IndexEntry {
        id: id.clone(),
        location: obs.location,
        fingerprint: PENDING_FINGERPRINT.to_owned(),
        new_asset: true,
        metadata: None,
    };
    state
        .db
        .commit_index(
            &root.root_id,
            Arc::new(vec![entry]),
            &state.device_id,
            now,
            &cancel,
        )
        .map_err(|_| Retry::Busy)?;
    Ok(Some(event))
}

fn indexed_at_path(
    state: &AppState,
    root_id: &str,
    key: &str,
) -> Result<Option<(String, Stamp, Option<i64>, bool)>, Retry> {
    state
        .db
        .read(|conn| {
            Ok(conn.query_row(
            "SELECT asset_id,size_bytes,file_mtime,file_created,coalesce(thumb_status='pending',1)
               FROM locations JOIN assets USING(asset_id) LEFT JOIN media_meta USING(asset_id)
               WHERE root_id=?1 AND path_key=?2 AND missing=0",
            [root_id, key],
            |r| Ok((r.get(0)?, Stamp { size: r.get(1)?, mtime: r.get(2)? }, r.get(3)?, r.get(4)?)),
        ).optional()?)
        })
        .map_err(|_| Retry::Busy)
}

#[cfg(test)]
#[path = "live_index_tests.rs"]
mod tests;
