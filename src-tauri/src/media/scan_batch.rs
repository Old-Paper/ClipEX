// 职责：累计缩略图统计并提交有界索引批次。
// 输入：已验证的索引记录、扫描状态、根标识和取消令牌。
// 输出：数据库批次、摘要计数及提交后通知。
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    cancel::CancelToken,
    db::index::IndexEntry,
    models::{IpcError, ScanSummary, ThumbStatus},
    state::AppState,
};

use super::THUMB_COMMIT_BATCH;

pub(super) fn account_thumb(summary: &mut ScanSummary, entry: &IndexEntry) {
    match entry.metadata.as_ref().map(|(_, _, m)| m.thumb_status) {
        Some(ThumbStatus::Pending) => summary.thumbs_pending += 1,
        Some(ThumbStatus::Failed) => summary.thumbs_failed += 1,
        _ => {}
    }
}

pub(super) fn flush_if_full(
    state: &AppState,
    root_id: &str,
    batch: &mut Vec<IndexEntry>,
    summary: &mut ScanSummary,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    if batch.len() >= THUMB_COMMIT_BATCH / 3 {
        flush(state, root_id, batch, summary, cancel)?;
    }
    Ok(())
}

pub(super) fn flush(
    state: &AppState,
    root_id: &str,
    batch: &mut Vec<IndexEntry>,
    summary: &mut ScanSummary,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    if batch.is_empty() {
        return Ok(());
    }
    let entries = Arc::new(std::mem::take(batch));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(std::io::Error::other)?;
    let now = i64::try_from(now.as_millis()).map_err(std::io::Error::other)?;
    state
        .db
        .commit_index(root_id, Arc::clone(&entries), &state.device_id, now, cancel)?;
    summary.indexed += entries.len() as u32;
    for entry in entries.iter() {
        state.hooks.on_asset_indexed(&entry.id, cancel);
    }
    Ok(())
}
