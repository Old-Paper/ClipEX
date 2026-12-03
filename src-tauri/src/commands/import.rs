// 职责：验证主窗原生投放或系统多文件选择，将可信路径交给统一导入服务。
// 输入：主窗原生 Drop、仅供匹配的 IPC 路径、系统选择结果与挂载目标。
// 输出：结构化导入结果；未获授权、取消或过期的请求不执行导入。
use std::time::Instant;
use tauri::{AppHandle, DragDropEvent, Manager, Webview, WebviewEvent, Window, WindowEvent};
use tauri_plugin_dialog::DialogExt;

use super::library::run_blocking;
use crate::{
    models::{ImportDropResult, IpcError},
    state::AppState,
};

mod copy;
mod grant;
mod paths;
mod service;
#[cfg(test)]
mod tests;
pub(crate) use grant::DropGrant;

fn native_drop(state: &AppState, event: &DragDropEvent) {
    if let DragDropEvent::Drop { paths, .. } = event {
        // Enter/Over/Leave may be delivered while the preceding Drop's IPC is queued.
        if let Ok(_probe) = crate::drag::DragSession::acquire() {
            state.drop_grant.record(paths, Instant::now());
        }
    }
}

pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let Some(state) = window.try_state::<AppState>() else {
        return;
    };
    match event {
        WindowEvent::DragDrop(drop) => native_drop(&state, drop),
        WindowEvent::Destroyed => state.drop_grant.clear(),
        _ => {}
    }
}

pub(crate) fn on_webview_event(view: &Webview, event: &WebviewEvent) {
    if view.label() != "main" || view.window().label() != "main" {
        return;
    }
    if let WebviewEvent::DragDrop(drop) = event {
        if let Some(state) = view.try_state::<AppState>() {
            native_drop(&state, drop);
        }
    }
}

fn require_main(view: &Webview) -> Result<(), IpcError> {
    if view.label() == "main" && view.window().label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new("forbidden", "只能从主窗口导入本机文件。"))
    }
}

async fn import_native(
    app: AppHandle,
    paths: Vec<String>,
    target_dir: Option<String>,
) -> Result<ImportDropResult, IpcError> {
    let scope = app.asset_protocol_scope();
    let handle = app.clone();
    run_blocking(app, move |state| {
        let result = service::import(state, &scope, &paths, target_dir.as_deref());
        if result.as_ref().is_ok_and(|result| result.mounted > 0) {
            crate::media::live_queue::refresh_watches(&handle);
        }
        result
    })
    .await
}

#[tauri::command]
pub async fn import_dropped_paths(
    app: AppHandle,
    webview: Webview,
    paths: Vec<String>,
    target_dir: Option<String>,
) -> Result<ImportDropResult, IpcError> {
    require_main(&webview)?;
    let unverified = || {
        IpcError::new(
            "import_unverified_drop",
            "无法确认此次本机文件拖放，请重新拖入或使用工具栏选择文件。",
        )
    };
    // Tauri queues JS events before running our native observer. Claim on the UI queue.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let native = owner
            .state::<AppState>()
            .drop_grant
            .claim(&paths, Instant::now());
        let _ = tx.send(native);
    })
    .map_err(|_| unverified())?;
    let trusted = rx.await.ok().flatten().ok_or_else(unverified)?;
    import_native(app, trusted, target_dir).await
}

#[tauri::command]
pub async fn import_picked_files(
    app: AppHandle,
    webview: Webview,
    target_dir: String,
) -> Result<Option<ImportDropResult>, IpcError> {
    require_main(&webview)?;
    let window = webview.window();
    let selection = tauri::async_runtime::spawn_blocking(move || {
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("选择要导入的本机文件")
            .blocking_pick_files()
    })
    .await
    .map_err(|_| IpcError::new("worker_failed", "系统文件选择器未能打开。"))?;
    let Some(selection) = selection else {
        return Ok(None);
    };
    if selection.is_empty() {
        return Ok(None);
    }
    if selection.len() > grant::MAX_DROP_PATHS {
        return Err(IpcError::new("import_too_many", "单次最多可选择 1024 项。"));
    }
    let paths = selection
        .into_iter()
        .map(|file| {
            let path = file.into_path().map_err(|_| paths::invalid())?;
            path.to_str().map(str::to_owned).ok_or_else(paths::invalid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Only the native picker supplies sources; no frontend path parameter or drop grant.
    import_native(app, paths, Some(target_dir)).await.map(Some)
}
