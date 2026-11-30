// 职责：只向主窗口暴露作用域搜索、AI 分面与固定预设控制台。
// 输入：显式语义模式、局部筛选、预设枚举与当前窗口。
// 输出：带本地降级的分页、分面计数，或受控外部打开结果。
use tauri::{AppHandle, Manager, Webview};

use super::library::run_blocking;
use crate::{
    models::{AiFacets, AiProviderPreset, AiSearchRequest, AiSearchResult, IpcError},
    state::AppState,
};

fn require_main(window: &Webview) -> Result<(), IpcError> {
    if window.label() != "main" || window.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口可使用 AI 搜索。"));
    }
    Ok(())
}

#[tauri::command]
pub async fn ai_open_preset_console(
    window: Webview,
    app: AppHandle,
    preset: AiProviderPreset,
) -> Result<(), IpcError> {
    require_main(&window)?;
    run_blocking(app, move |s| s.ai.open_preset_console(preset)).await
}

#[tauri::command]
pub async fn ai_list_facets(
    window: Webview,
    app: AppHandle,
    root_id: Option<String>,
) -> Result<AiFacets, IpcError> {
    require_main(&window)?;
    run_blocking(app, move |s| s.db.ai_list_facets(root_id.as_deref())).await
}

#[tauri::command]
pub async fn ai_search_assets(
    window: Webview,
    app: AppHandle,
    request: AiSearchRequest,
) -> Result<AiSearchResult, IpcError> {
    require_main(&window)?;
    let service = app.state::<AppState>().ai.clone();
    let mut result = service.search_assets(request).await?;
    let video = app.try_state::<super::video::VideoState>();
    super::still::decorate_thumbs(video.as_deref(), &mut result.page);
    Ok(result)
}
