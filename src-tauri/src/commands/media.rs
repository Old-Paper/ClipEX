// 职责：提供后台媒体队列快照与已挂载待补齐素材的优先级提示。
// 输入：主窗口请求、可见/悬停素材 UUID 与应用媒体队列。
// 输出：脱敏状态与有界优先级变更，不接受路径或创建挂载授权。
use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::state::AppState;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
pub struct MediaEnrichmentStatus {
    pub paused: bool,
    pub queued: u32,
    pub running: bool,
    pub completed: u32,
    pub failed: u32,
    pub locked: u32,
    pub inaccessible: u32,
    pub timed_out: u32,
    pub skipped: u32,
}

#[tauri::command]
pub fn media_enrichment_status(state: State<'_, AppState>) -> MediaEnrichmentStatus {
    state.enrichment.status()
}

#[tauri::command]
pub fn prioritize_media_enrichment(
    state: State<'_, AppState>,
    visible_ids: Vec<String>,
    hovered_id: Option<String>,
) {
    state.enrichment.prioritize(visible_ids, hovered_id);
}
