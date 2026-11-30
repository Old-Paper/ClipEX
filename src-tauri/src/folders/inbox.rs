// 职责：安全创建挂载根直属的未分类文件夹并给出在线计数。
// 输入：已登记的挂载根、索引中的位置及实际磁盘状态。
// 输出：经复核的普通目录、每个在线库的直属素材数。
use std::{fs, io::ErrorKind};

use super::{
    mounted,
    paths::{ignored, name, PinnedDir},
};
use crate::{
    models::{IpcError, PortalInboxCount},
    state::AppState,
};

pub const UNCATEGORIZED_DIR: &str = "未分类";

pub fn ensure_uncategorized_folder(s: &AppState, root_id: &str) -> Result<(), IpcError> {
    super::serialized(s, || {
        let root = mounted(s, root_id)?;
        ensure_at_root(&mut PinnedDir::root(&root, &s.data_dir)?)
    })
}

pub(crate) fn ensure_at_root(root: &mut PinnedDir) -> Result<(), IpcError> {
    // `create_dir` is not recursive and never replaces a directory, file or junction.
    match fs::create_dir(root.path.join(UNCATEGORIZED_DIR)) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err.into()),
    }
    root.descend(UNCATEGORIZED_DIR)
}

pub fn list_inbox(s: &AppState) -> Result<Vec<PortalInboxCount>, IpcError> {
    let mut result = Vec::new();
    for root in s.db.mounted_roots()? {
        let Ok(mut dir) = PinnedDir::root(&root, &s.data_dir) else {
            continue;
        };
        let count = if dir.descend(UNCATEGORIZED_DIR).is_ok() {
            count_files(s, &root.root_id, &dir)?
        } else {
            0
        };
        result.push(PortalInboxCount {
            root_id: root.root_id,
            count,
        });
    }
    Ok(result)
}

fn count_files(s: &AppState, root_id: &str, dir: &PinnedDir) -> Result<u32, IpcError> {
    let prefix = format!("{UNCATEGORIZED_DIR}/");
    let paths = s.db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT rel_path FROM locations WHERE root_id=?1 AND missing=0 AND rel_path GLOB (?2 || '*')",
        )?;
        let rows = stmt.query_map([root_id, prefix.as_str()], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    Ok(paths
        .iter()
        .filter_map(|path| path.strip_prefix(&prefix))
        .filter(|leaf| name(leaf).is_ok())
        .filter(|leaf| {
            fs::symlink_metadata(dir.path.join(leaf)).is_ok_and(|m| m.is_file() && !ignored(&m))
        })
        .count()
        .try_into()
        .unwrap_or(u32::MAX))
}
