// 职责：安全取消挂载本机素材根，不改动磁盘内容或素材元数据。
// 输入：已挂载根 UUID、应用状态与 asset 协议撤销回调。
// 输出：撤销运行时权限后原子移除挂载和位置，或报告可恢复的拒绝原因。
use std::{fs, path::Path};

use super::{mounted, paths::PinnedDir, serialized, vault};
use crate::{models::IpcError, state::AppState};

pub fn remove_root(
    state: &AppState,
    root_id: &str,
    forbid: impl Fn(&Path) -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    serialized(state, || {
        let _scan = state
            .scan_slot
            .try_lock()
            .map_err(|_| IpcError::new("scan_busy", "索引扫描正在进行，稍后可取消挂载。"))?;
        let root = mounted(state, root_id)?;
        let settings = state.settings.read().unwrap();
        if settings.sync.backup_root_ids.iter().any(|id| id == root_id) {
            return Err(IpcError::new(
                "root_in_backup",
                "请先在同步设置中取消选中此备份目录，再取消挂载。",
            ));
        }
        let checked = PinnedDir::root(&root, &state.data_dir).map_err(|_| {
            IpcError::new(
                "root_unavailable",
                "无法验证素材根目录，请恢复原目录后再取消挂载。",
            )
        })?;
        if !trash_is_empty(checked.clone()).unwrap_or(false) {
            return Err(IpcError::new(
                "root_trash_not_empty",
                "无法确认此目录的回收站为空，请先恢复或清空回收站，再取消挂载。",
            ));
        }
        // Fail closed: if the database is busy after revocation, retry the detach;
        // restarting would restore the scope from the still-registered root.
        state
            .root_scope
            .revoke(&root.path_key, &checked.path, forbid)?;
        state.db.detach_root(root_id)
    })
}

fn trash_is_empty(root: PinnedDir) -> Result<bool, IpcError> {
    let Some(trash) = vault::vault(root, false)? else {
        return Ok(true);
    };
    Ok(fs::read_dir(&trash.path)?.next().is_none())
}
