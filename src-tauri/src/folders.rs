// 职责：汇总受管文件夹树与有守护的磁盘变更。
// 输入：应用状态、已登记挂载根 UUID 和相对路径。
// 输出：IPC 可用服务、统一工作互斥与原子 JSON 持久化。
mod asset_rename;
pub mod inbox;
mod inbox_move;
pub(crate) mod mutate;
pub(crate) mod order;
pub(crate) mod order_sync;
mod order_versions;
pub use order_sync::mount_root;
pub(crate) mod paths;
mod remove_root;
pub(crate) mod rename;
mod restore;
#[cfg(test)]
mod tests;
mod trash;
mod tree;
mod vault;

use std::{
    io::{self, Write},
    path::Path,
};

use serde::Serialize;

use crate::{cancel::CancelToken, db::MediaRoot, models::IpcError, state::AppState};

pub use asset_rename::rename_asset;
pub use inbox_move::{move_assets_recorded, replay_asset_moves, move_assets_to_subfolder, move_uncategorized_assets};
pub use mutate::{create_folder, move_folder, rename_folder, reorder_folder, reveal_folder};
pub(crate) use paths::TRASH as TRASH_DIR;
pub use remove_root::remove_root;
pub use restore::restore_trash;
pub use trash::{clear_trash, delete_trash, list_trash, trash_assets, trash_folder};
pub use tree::{list_folders, list_subfolder_covers};

pub(crate) fn is_trash_location(rel: &str) -> bool {
    rel.split('/')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(TRASH_DIR))
}

fn mounted(s: &AppState, root_id: &str) -> Result<MediaRoot, IpcError> {
    s.db.get_root(root_id)?
        .ok_or_else(|| IpcError::new("root_not_found", "找不到已挂载的素材根目录。"))
}

pub(crate) fn serialized<T>(
    s: &AppState,
    f: impl FnOnce() -> Result<T, IpcError>,
) -> Result<T, IpcError> {
    let _slot = s
        .import_slot
        .try_lock()
        .map_err(|_| IpcError::new("folder_busy", "另一项素材或目录操作正在进行。"))?;
    f()
}

fn disk_work<T>(
    s: &AppState,
    f: impl FnOnce(&CancelToken) -> Result<T, IpcError>,
) -> Result<T, IpcError> {
    serialized(s, || {
        let _scan = s
            .scan_slot
            .try_lock()
            .map_err(|_| IpcError::new("scan_busy", "索引扫描正在进行，暂不能变更磁盘。"))?;
        let work = s.guard.begin_work()?;
        f(&work.cancel)
    })
}

fn ready(cancel: &CancelToken) -> Result<(), IpcError> {
    if cancel.is_cancelled() {
        return Err(IpcError::new(
            "guard_paused",
            "已暂停磁盘操作，稍后可重试。",
        ));
    }
    Ok(())
}

pub(crate) fn write_json(dir: &Path, name: &str, data: &impl Serialize) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(file.as_file_mut(), data)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(dir.join(name)).map_err(|err| err.error)?;
    Ok(())
}
