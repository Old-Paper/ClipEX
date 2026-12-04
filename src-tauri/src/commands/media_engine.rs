// 职责：提供主窗口媒体引擎体检、原生路径选择和恢复默认命令。
// 输入：主窗口、具名工具种类；不接受前端传入的程序路径或参数。
// 输出：受限子进程校验后的工具快照；取消选择不修改配置。
use super::library::run_blocking;
use crate::{
    cancel::CancelToken,
    models::{IpcError, MediaEngineHealth, MediaToolKind},
};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[cfg(test)]
#[path = "media_engine_retry_tests.rs"]
mod retry_tests;

fn after_engine_action(
    state: &crate::state::AppState,
    mut health: MediaEngineHealth,
) -> MediaEngineHealth {
    if health.ready {
        match state.db.retry_failed_av() {
            Ok(ids) if !ids.is_empty() => {
                health
                    .message
                    .push_str(&format!(" 已安排重试 {} 项失败的音视频预览。", ids.len()));
                for id in ids {
                    state.enrichment.enqueue(id);
                }
            }
            Ok(_) => (),
            Err(_) => health.message.push_str(" 未能安排重试，请稍后重新检测。"),
        }
    }
    health
}

#[tauri::command]
pub async fn get_media_engine_health(app: AppHandle) -> Result<MediaEngineHealth, IpcError> {
    run_blocking(app, |s| {
        Ok(s.media_engine.health(&CancelToken::new(), false))
    })
    .await
}

#[tauri::command]
pub async fn refresh_media_engine(app: AppHandle) -> Result<MediaEngineHealth, IpcError> {
    run_blocking(app, |s| {
        Ok(after_engine_action(
            s,
            s.media_engine.health(&CancelToken::new(), true),
        ))
    })
    .await
}

#[tauri::command]
pub async fn restore_media_engine_defaults(app: AppHandle) -> Result<MediaEngineHealth, IpcError> {
    run_blocking(app, |s| {
        Ok(after_engine_action(s, s.media_engine.configure(None)?))
    })
    .await
}

#[tauri::command]
pub async fn pick_media_engine_executable(
    app: AppHandle,
    window: WebviewWindow,
    tool: MediaToolKind,
) -> Result<Option<MediaEngineHealth>, IpcError> {
    run_blocking(app, move |s| {
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(format!("选择 {}", tool.name()))
            .add_filter("可执行文件", &["exe"])
            .blocking_pick_file();
        let Some(file) = selected else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(|_| IpcError::new("invalid_path", "请选择本机可执行文件。"))?;
        Ok(Some(after_engine_action(
            s,
            s.media_engine.configure(Some((tool, path)))?,
        )))
    })
    .await
}
