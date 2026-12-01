// 职责：只接受主 Webview 当前原生拖放，调度磁盘导入和索引复扫。
// 输入：Tauri 原生拖放事件、等同路径列表、可选目标目录及 AppState。
// 输出：结构化导入结果；未通过一次性授权的请求不访问文件系统。
use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager, Window, WindowEvent};

use super::library::run_blocking;
use crate::{
    models::{ImportDropResult, IpcError},
    state::AppState,
};

mod copy;
mod paths;
mod service;
#[cfg(test)]
mod tests;

const MAX_DROP_PATHS: usize = 1024;
const GRANT_TTL: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct DropGrant(Mutex<Option<(Instant, Vec<String>)>>);

impl DropGrant {
    fn record(&self, dropped: &[PathBuf], now: Instant) {
        let paths = (1..=MAX_DROP_PATHS)
            .contains(&dropped.len())
            .then(|| {
                dropped
                    .iter()
                    .map(|p| p.to_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        *self.0.lock().unwrap() = paths.map(|paths| (now, paths));
    }

    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }

    fn claim(&self, paths: &[String], now: Instant) -> bool {
        let mut slot = self.0.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|(issued, _)| now.duration_since(*issued) > GRANT_TTL)
        {
            *slot = None;
        }
        if slot.as_ref().is_some_and(|(_, granted)| granted == paths) {
            *slot = None;
            return true;
        }
        false
    }
}

pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    use tauri::DragDropEvent;

    // A top-level WebviewWindow synthesizes WindowEvent, not WebviewEvent.
    if window.label() != "main" {
        return;
    }
    let Some(state) = window.try_state::<AppState>() else {
        return;
    };
    match event {
        WindowEvent::DragDrop(DragDropEvent::Enter { .. } | DragDropEvent::Leave)
        | WindowEvent::Destroyed => {
            state.drop_grant.clear();
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            // An outgoing ClipEX OLE loop owns this guard until DoDragDrop returns.
            if let Ok(_probe) = crate::drag::DragSession::acquire() {
                state.drop_grant.record(paths, Instant::now());
            } else {
                state.drop_grant.clear();
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn import_dropped_paths(
    app: AppHandle,
    paths: Vec<String>,
    target_dir: Option<String>,
) -> Result<ImportDropResult, IpcError> {
    // Tauri queues its JS event before invoking the Rust listener. Claim on the same UI
    // event loop so the native notification has completed before ownership is verified.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let allowed = owner
            .state::<AppState>()
            .drop_grant
            .claim(&paths, Instant::now());
        let _ = tx.send(allowed.then_some(paths));
    })
    .map_err(|_| IpcError::new("import_unverified_drop", "无法确认文件拖放，请重试。"))?;

    let scope = app.asset_protocol_scope();
    let handle = app.clone();
    run_blocking(app, move |state| {
        let paths =
            rx.recv().ok().flatten().ok_or_else(|| {
                IpcError::new("import_unverified_drop", "无法确认文件拖放，请重试。")
            })?;
        let result = service::import(state, &scope, &paths, target_dir.as_deref());
        if result.as_ref().is_ok_and(|result| result.mounted > 0) {
            crate::media::live_queue::refresh_watches(&handle);
        }
        result
    })
    .await
}
