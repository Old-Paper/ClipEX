// 职责：将已提交的媒体元数据按 ID 合并后发送到主窗口。
// 输入：单文件索引工作线程的提交结果。
// 输出：不含绝对路径的主窗口批量事件。
use std::{collections::BTreeMap, sync::Mutex, time::Duration};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use ts_rs::TS;

use crate::{
    commands::media::MediaEnrichmentStatus,
    models::{MediaType, ThumbStatus},
};

#[derive(Clone, Serialize, TS)]
pub(crate) struct MediaMetadataUpdate {
    pub asset_id: String,
    pub root_id: String,
    pub rel_path: String,
    pub media_type: MediaType,
    #[ts(type = "number | null")]
    pub duration_ms: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumb_status: ThumbStatus,
    pub thumb_rel_path: Option<String>,
    #[ts(type = "number")]
    pub indexed_at: i64,
    pub inserted: bool,
    pub replaced_asset_id: Option<String>,
}

#[derive(Default)]
pub(super) struct Updates(Mutex<BTreeMap<String, MediaMetadataUpdate>>);

pub(super) fn publish_status(app: &AppHandle, status: MediaEnrichmentStatus) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.emit_to(
            tauri::EventTarget::webview_window("main"),
            "media-enrichment-status",
            status,
        );
    }
}

pub(crate) fn publish_root(app: &AppHandle, root_id: String) {
    let service = app.state::<super::live_queue::LiveMedia>();
    // Serialize root invalidation against emissions of already-drained updates.
    let _events = service.updates.0.lock().unwrap();
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.emit_to(
            tauri::EventTarget::webview_window("main"),
            "library-index-changed",
            root_id,
        );
    }
}

pub(super) fn publish(app: &AppHandle, update: MediaMetadataUpdate) {
    let service = app.state::<super::live_queue::LiveMedia>();
    let mut updates = service.updates.0.lock().unwrap();
    let start = updates.is_empty();
    let mut update = update;
    if let Some(replaced) = update.replaced_asset_id.as_ref() {
        updates.remove(replaced);
    }
    if let Some(old) = updates.get(&update.asset_id) {
        update.inserted |= old.inserted;
        update.replaced_asset_id = update
            .replaced_asset_id
            .or_else(|| old.replaced_asset_id.clone());
    }
    updates.insert(update.asset_id.clone(), update);
    if start {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let service = app.state::<super::live_queue::LiveMedia>();
            let mut updates = service.updates.0.lock().unwrap();
            let mut batch = std::mem::take(&mut *updates)
                .into_values()
                .collect::<Vec<_>>();
            let state = app.state::<crate::state::AppState>();
            // A worker may finish publishing after its location or probe generation changed.
            let checked = state.db.read(|conn| {
                let mut current = conn.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM locations l JOIN media_meta m USING(asset_id)
                     WHERE l.asset_id=?1 AND l.root_id=?2 AND l.rel_path=?3 AND l.missing=0
                       AND m.indexed_at=?4)",
                )?;
                batch.retain(|item| {
                    current
                        .query_row(
                            rusqlite::params![
                                item.asset_id,
                                item.root_id,
                                item.rel_path,
                                item.indexed_at
                            ],
                            |row| row.get::<_, bool>(0),
                        )
                        .unwrap_or(false)
                });
                Ok(())
            });
            if checked.is_ok() && !batch.is_empty() {
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.emit_to(
                        tauri::EventTarget::webview_window("main"),
                        "media-metadata-updated",
                        batch,
                    );
                }
            }
        });
    }
}
