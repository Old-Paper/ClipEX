// 职责：为安全观测到的新增文件提交首阶段索引。
// 输入：受管根、已验证的位置快照与取消令牌。
// 输出：待补齐的新素材和前端插入事件，不解码媒体内容。
use std::sync::Arc;

use crate::{
    cancel::CancelToken,
    db::{enrichment::PENDING_FINGERPRINT, index::IndexEntry, notes::unix_ms},
    models::ThumbStatus,
    state::AppState,
};

use super::super::{live_events::MediaMetadataUpdate, probe::classify, walk::Observation};
use super::{Change, Retry};

pub(super) fn insert(
    state: &AppState,
    root: &str,
    obs: Observation,
    cancel: &CancelToken,
) -> Result<Change, Retry> {
    let id = uuid::Uuid::new_v4().to_string();
    let (kind, _) = classify(&obs.path);
    let now = unix_ms();
    let event = MediaMetadataUpdate {
        asset_id: id.clone(),
        root_id: root.to_owned(),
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
        id,
        location: obs.location,
        fingerprint: PENDING_FINGERPRINT.to_owned(),
        new_asset: true,
        metadata: None,
    };
    state
        .db
        .commit_index(root, Arc::new(vec![entry]), &state.device_id, now, cancel)
        .map_err(|_| Retry::Busy)?;
    Ok(Change::Metadata(Box::new(event)))
}
