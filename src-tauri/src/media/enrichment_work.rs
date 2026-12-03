// 职责：在扫描锁之外读取、探测并按索引代次发布一个素材的补齐结果。
// 输入：已授权挂载中的 UUID、资源守护及协作式取消令牌。
// 输出：已提交事件，或区分暂时占用、超时、坏媒体与过期版本的结果。
use std::{io, sync::Arc};

#[path = "enrichment_tools.rs"]
mod tools;
pub(crate) use tools::ToolCache;

use crate::{
    cancel::CancelToken,
    db::{enrichment::{IdentityCommit, PENDING_FINGERPRINT}, DbError},
    models::{MediaType, ThumbStatus},
    state::AppState,
};

use super::{
    fingerprint::{current_version, fingerprint_pinned},
    live_events::MediaMetadataUpdate,
    live_index::pinned_source,
    paths::path_key,
    probe::{background_probe, discard_candidate, BackgroundProbeError, MediaTools},
    walk::{ignore, pin_shared_leaf},
};

pub(super) enum Outcome {
    Published(MediaMetadataUpdate),
    Rebound(MediaMetadataUpdate),
    Busy,
    Locked,
    Inaccessible,
    TimedOut,
    Failed,
    Skipped,
    Absent,
}

pub(super) fn run(state: &AppState, id: &str, cancel: &CancelToken) -> Outcome {
    let mut work = match state.db.work_for_enrichment(id) {
        Ok(Some(work)) => work,
        Ok(None) => return Outcome::Absent,
        Err(err) => return db_error(err),
    };
    let Ok(_lease) = state.guard.begin_enrichment(cancel.clone()) else {
        return Outcome::Busy;
    };
    if cancel.is_cancelled() {
        return Outcome::Busy;
    }
    let (_dir, source) = match pinned_source(&work.root, &work.relative, state) {
        Ok(Some(source)) => source,
        Ok(None) => return Outcome::Skipped,
        Err(_) => return Outcome::Inaccessible,
    };
    if path_key(&source).ok().as_deref() != Some(work.key.as_str()) {
        return Outcome::Skipped;
    }
    let leaf = match pin_shared_leaf(&source) {
        Ok(leaf) => leaf,
        Err(error) => return file_error(error),
    };
    let meta = match leaf.metadata() {
        Ok(meta) => meta,
        Err(error) => return file_error(error),
    };
    let sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if source
        .file_name()
        .and_then(|name| name.to_str())
        .is_none_or(|name| ignore(name, &meta, sidecars))
    {
        return Outcome::Skipped;
    }
    let (digest, version) = match fingerprint_pinned(&source, &leaf, work.stamp) {
        Ok(value) => value,
        Err(error) => return file_error(error),
    };
    if work.digest == PENDING_FINGERPRINT {
        // No filesystem reads or probes under the scan lock: only the identity CAS.
        let Ok(_slot) = state.scan_slot.try_lock() else {
            return Outcome::Busy;
        };
        match state.db.commit_enrichment_identity(work.clone(), digest.clone(), cancel.clone()) {
            Ok(IdentityCommit::Verified) => work.digest.clone_from(&digest),
            Ok(IdentityCommit::Rebound { asset_id, indexed_at }) => {
                return Outcome::Rebound(MediaMetadataUpdate {
                    asset_id,
                    root_id: work.root.root_id,
                    rel_path: work.relative,
                    media_type: work.kind,
                    duration_ms: None,
                    width: None,
                    height: None,
                    thumb_status: ThumbStatus::Pending,
                    thumb_rel_path: None,
                    indexed_at,
                    inserted: true,
                    replaced_asset_id: Some(work.id),
                });
            }
            Ok(IdentityCommit::Stale) if cancel.is_cancelled() => return Outcome::Busy,
            Ok(IdentityCommit::Stale) => return Outcome::Skipped,
            Err(error) => return db_error(error),
        }
    } else if work.digest != digest {
        return Outcome::Skipped;
    }
    let tools = if matches!(work.kind, MediaType::Audio | MediaType::Video) {
        state.enrichment.tools(state.sidecar_dir.as_deref(), cancel)
    } else {
        Arc::new(MediaTools::default())
    };
    if cancel.is_cancelled() {
        return Outcome::Busy;
    }
    let cache_root = state.data_dir.join("thumbs");
    let cache_key = format!("{id}.{}", uuid::Uuid::new_v4());
    let mut result = match background_probe(
        &source,
        &leaf,
        &cache_key,
        &cache_root,
        work.kind,
        &work.ext,
        &tools,
        cancel,
    ) {
        Ok(result) => result,
        Err(BackgroundProbeError::Locked) => return Outcome::Locked,
        Err(BackgroundProbeError::Inaccessible) => return Outcome::Inaccessible,
        Err(BackgroundProbeError::TimedOut) => return Outcome::TimedOut,
        Err(BackgroundProbeError::Cancelled) => return Outcome::Busy,
    };
    let freshness = if cancel.is_cancelled() {
        Some(Outcome::Busy)
    } else {
        match current_version(&source) {
            Ok(latest) if latest == version => None,
            Ok(_) => Some(Outcome::Skipped),
            Err(error) => Some(file_error(error)),
        }
    };
    if let Some(outcome) = freshness {
        discard_event_candidate(&cache_root, result.thumb_rel_path.as_deref(), &work.ext);
        return outcome;
    }
    result.width = result.width.or(work.width);
    result.height = result.height.or(work.height);
    result.duration_ms = result.duration_ms.or(work.duration_ms);
    let event = MediaMetadataUpdate {
        asset_id: work.id.clone(),
        root_id: work.root.root_id.clone(),
        rel_path: work.relative.clone(),
        media_type: work.kind,
        duration_ms: result.duration_ms,
        width: result.width,
        height: result.height,
        thumb_status: result.thumb_status,
        thumb_rel_path: result.thumb_rel_path.clone(),
        indexed_at: work.indexed_at,
        inserted: false,
        replaced_asset_id: None,
    };
    match state
        .db
        .commit_enrichment(work.clone(), digest, result, cancel.clone())
    {
        Ok(true) => {
            if event.thumb_status == ThumbStatus::Ready {
                state.hooks.on_asset_indexed(id, cancel);
            }
            Outcome::Published(event)
        }
        Ok(false) => {
            discard_event_candidate(&cache_root, event.thumb_rel_path.as_deref(), &work.ext);
            if cancel.is_cancelled() {
                Outcome::Busy
            } else {
                Outcome::Skipped
            }
        }
        Err(error) => {
            discard_event_candidate(&cache_root, event.thumb_rel_path.as_deref(), &work.ext);
            db_error(error)
        }
    }
}

fn discard_event_candidate(cache_root: &std::path::Path, relative: Option<&str>, ext: &str) {
    if let Some(relative) = relative {
        discard_candidate(cache_root, relative, ext);
    }
}

fn db_error(error: DbError) -> Outcome {
    match error {
        DbError::QueueFull => Outcome::Busy,
        DbError::Sqlite(ref error) if DbError::is_busy(error) => Outcome::Busy,
        _ => Outcome::Failed,
    }
}

fn file_error(error: io::Error) -> Outcome {
    match error.raw_os_error() {
        #[cfg(windows)]
        Some(32 | 33) => Outcome::Locked,
        _ if error.kind() == io::ErrorKind::TimedOut => Outcome::TimedOut,
        _ if error.kind() == io::ErrorKind::PermissionDenied => Outcome::Inaccessible,
        _ if matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
        ) =>
        {
            Outcome::Skipped
        }
        _ => Outcome::Failed,
    }
}
