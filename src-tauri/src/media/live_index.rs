// 职责：对账单个已防抖的路径和已配对的改名，不执行重解码。
// 输入：挂载库内文件通知、扫描锁、设置与已提交索引。
// 输出：前端失效通知、待补齐素材或挂载根复扫请求。
use std::{fs, path::Path};

use crate::{
    cancel::CancelToken,
    db::{enrichment::PENDING_FINGERPRINT, notes::unix_ms, MediaRoot},
    state::AppState,
};

use super::{
    fingerprint::fingerprint,
    live_events::MediaMetadataUpdate,
    paths::{is_reparse_point, path_key},
    probe::classify,
    walk::{ignore, ignore_live_path, observe},
};

#[path = "live_index_insert.rs"]
mod live_index_insert;
#[path = "live_index_source.rs"]
mod live_index_source;
pub(super) use live_index_source::pinned_source;

#[cfg(test)]
use crate::models::ThumbStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Retry {
    Busy,
    File,
}

pub(super) enum Change {
    None,
    Metadata(Box<MediaMetadataUpdate>),
    Root(String),
    Rescan,
}

pub(super) fn apply_notice(
    state: &AppState,
    path: &Path,
    renamed_from: Option<&Path>,
    modified_only: bool,
) -> Result<Change, Retry> {
    let Ok(key) = path_key(path) else {
        return Ok(Change::None);
    };
    let sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if ignore_live_path(path, sidecars) {
        return match renamed_from.filter(|old| !ignore_live_path(old, sidecars)) {
            Some(old) => apply_notice(state, old, None, false),
            None => Ok(Change::None),
        };
    }
    let _scan = state.scan_slot.try_lock().map_err(|_| Retry::Busy)?;
    let roots = state.db.mounted_roots().map_err(|_| Retry::Busy)?;
    let Some(root) = roots
        .into_iter()
        .find(|root| relative_key(&root.path_key, &key))
    else {
        return Ok(Change::None);
    };
    let cancel = CancelToken::new();
    let relative = relative_path(&root, path);
    let Some((_dir, source)) = (match pinned_source(&root, &relative, state) {
        Ok(source) => source,
        // A vanished parent (or an unreadable root) must not be traversed to infer absence.
        Err(_) => return Ok(Change::Rescan),
    }) else {
        return Ok(Change::None);
    };
    let root_id = &root.root_id;
    let old = state
        .db
        .live_prior(root_id, &key)
        .map_err(|_| Retry::Busy)?;
    let meta = match fs::symlink_metadata(&source) {
        Ok(meta) if is_reparse_point(&meta) => return Ok(Change::Rescan),
        Ok(meta) if meta.is_dir() => {
            return Ok(if modified_only {
                Change::None
            } else {
                Change::Rescan
            });
        }
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return if let Some(old) = old {
                remove(state, root_id, old.id, key, &cancel)
            } else if state
                .db
                .live_has_children(root_id, &key)
                .map_err(|_| Retry::Busy)?
            {
                Ok(Change::Rescan)
            } else {
                Ok(Change::None)
            };
        }
        Err(_) => return Err(Retry::File),
    };
    let Some(leaf) = source.file_name().and_then(|name| name.to_str()) else {
        return Ok(Change::None);
    };
    if !meta.is_file() || ignore(leaf, &meta, sidecars) {
        return Ok(if old.is_some() {
            Change::Rescan
        } else {
            Change::None
        });
    }
    let root_path =
        super::paths::current_root(&root.display_path, &root.path_key).map_err(|_| Retry::File)?;
    let obs = observe(&root_path, &source, &meta).map_err(|_| Retry::File)?;
    if obs.location.path_key != key {
        return Ok(Change::None);
    }
    let paired = if old.is_none() {
        rename_source(state, &root, renamed_from, &obs)?
    } else {
        None
    };
    if let Some((id, old_key)) = paired {
        return refresh(state, root_id, id, old_key, obs, &cancel);
    }
    if let Some(old) = old {
        let loc = &obs.location;
        let same = old.stamp == loc.stamp && old.created == loc.file_created;
        if same && old.rel == loc.rel_path {
            if old.digest == PENDING_FINGERPRINT {
                state.enrichment.enqueue(old.id);
                return Ok(Change::None);
            }
            if fingerprint(&obs.path, loc.stamp)
                .map_err(|_| Retry::File)?
                .0
                == old.digest
            {
                if old.pending {
                    state.enrichment.enqueue(old.id);
                }
                return Ok(Change::None);
            }
        }
        return refresh(state, root_id, old.id, key, obs, &cancel);
    }
    // An unverified former path still needs reconciliation without transferring metadata.
    if renamed_from
        .and_then(|p| path_key(p).ok())
        .is_some_and(|old_key| old_key != key && relative_key(&root.path_key, &old_key))
    {
        return Ok(Change::Rescan);
    }
    live_index_insert::insert(state, root_id, obs, &cancel)
}

pub(crate) fn index_filed(
    state: &AppState,
    path: &Path,
    root_id: &str,
    cancel: &CancelToken,
) -> Result<(), crate::models::IpcError> {
    let error = || {
        crate::models::IpcError::new(
            "media_conflict_index_pending",
            "已保留媒体，但尚未提交素材索引，请重试。",
        )
    };
    loop {
        crate::db::index::check_cancel(cancel)?;
        match apply_notice(state, path, None, false) {
            Ok(Change::Rescan) | Err(Retry::File) => return Err(error()),
            Err(Retry::Busy) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Ok(_) => break,
        }
    }
    let key = path_key(path)?;
    state.db.live_prior(root_id, &key)?.ok_or_else(error)?;
    Ok(())
}

fn relative_key(root_key: &str, key: &str) -> bool {
    key.strip_prefix(root_key).is_some_and(|suffix| {
        !suffix.is_empty() && (root_key.ends_with('/') || suffix.starts_with('/'))
    })
}

fn relative_path(root: &MediaRoot, path: &Path) -> String {
    let mut remaining = path.components();
    for _ in Path::new(&root.display_path).components() {
        remaining.next();
    }
    remaining
        .as_path()
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn rename_source(
    state: &AppState,
    root: &MediaRoot,
    from: Option<&Path>,
    obs: &super::walk::Observation,
) -> Result<Option<(String, String)>, Retry> {
    let Some((from, key)) = from.and_then(|p| Some((p, path_key(p).ok()?))) else {
        return Ok(None);
    };
    if !relative_key(&root.path_key, &key) || key == obs.location.path_key {
        return Ok(None);
    }
    let Some(old) = state
        .db
        .live_prior(&root.root_id, &key)
        .map_err(|_| Retry::Busy)?
    else {
        return Ok(None);
    };
    if old.stamp.size != obs.location.stamp.size || old.digest == PENDING_FINGERPRINT {
        return Ok(None);
    }
    let Some((_parent, old_path)) =
        pinned_source(root, &relative_path(root, from), state).map_err(|_| Retry::File)?
    else {
        return Ok(None);
    };
    if crate::folders::paths::present(&old_path).map_err(|_| Retry::File)? {
        return Ok(None);
    }
    let (digest, _) = fingerprint(&obs.path, obs.location.stamp).map_err(|_| Retry::File)?;
    Ok((old.digest == digest).then_some((old.id, key)))
}

fn refresh(
    state: &AppState,
    root: &str,
    id: String,
    old_key: String,
    obs: super::walk::Observation,
    cancel: &CancelToken,
) -> Result<Change, Retry> {
    let (kind, ext) = classify(&obs.path);
    state
        .db
        .commit_live_update(
            root.to_owned(),
            id.clone(),
            old_key,
            obs.location,
            kind,
            ext,
            unix_ms(),
            cancel,
        )
        .map_err(|_| Retry::Busy)?;
    state.enrichment.enqueue(id);
    Ok(Change::Root(root.to_owned()))
}

fn remove(
    state: &AppState,
    root: &str,
    id: String,
    key: String,
    cancel: &CancelToken,
) -> Result<Change, Retry> {
    let changed = state
        .db
        .live_mark_missing(root.to_owned(), id, key, cancel)
        .map_err(|_| Retry::Busy)?;
    Ok(if changed {
        Change::Root(root.to_owned())
    } else {
        Change::None
    })
}

pub(super) use super::fast_index::reconcile_root;

#[cfg(test)]
fn apply(state: &AppState, path: &Path, from: Option<&Path>) -> Result<Change, Retry> {
    apply_notice(state, path, from, false)
}

#[cfg(test)]
fn index(state: &AppState, path: &Path) -> Result<Option<MediaMetadataUpdate>, Retry> {
    Ok(match apply(state, path, None)? {
        Change::Metadata(event) => Some(*event),
        _ => None,
    })
}

#[cfg(test)]
#[path = "live_reconcile_tests.rs"]
mod reconcile_tests;
#[cfg(test)]
#[path = "live_index_tests.rs"]
mod tests;
