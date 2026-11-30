// 职责：health_check 冒烟命令，验证 React ↔ Rust IPC 与数据库状态。
// 输入：托管的 AppState（只读连接、当前设置）与应用包信息。
// 输出：HealthStatus DTO 或具名 IPC 错误；不执行写入、不返回本地路径。
use tauri::{AppHandle, State};

use crate::models::{HealthStatus, IpcError};
use crate::state::AppState;

#[tauri::command]
pub fn health_check(app: AppHandle, state: State<'_, AppState>) -> Result<HealthStatus, IpcError> {
    let db = state.db.health()?;
    let memory_tier = state
        .settings
        .read()
        .map_err(|_| IpcError::new("state_unavailable", "Settings lock poisoned"))?
        .memory_tier;
    Ok(HealthStatus {
        app_version: app.package_info().version.to_string(),
        sqlite_version: db.sqlite_version,
        user_version: db.user_version,
        wal_enabled: db.journal_mode == "wal",
        journal_mode: db.journal_mode,
        foreign_keys: db.foreign_keys,
        memory_tier,
    })
}
