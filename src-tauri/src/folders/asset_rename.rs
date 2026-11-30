// 职责：在线素材仅在原目录内安全改名并同步更新位置索引。
// 输入：素材 UUID、编辑时所见文件名和新主名（不含原扩展名）。
// 输出：实际保存的文件名，失败不覆盖任何文件并尽可能恢复原位置。
use std::{io, path::Path};

use super::{
    disk_work, mounted,
    mutate::{collision, io_error, rollback_error},
    paths::{component_name, join, present, relative, source, split, PinnedDir},
    ready,
};
use crate::{
    db::folder_index::LocationChange, media::paths::path_key, models::IpcError, state::AppState,
};

fn unavailable() -> IpcError {
    IpcError::new(
        "asset_rename_stale",
        "素材已离线或文件名已改变，请刷新后重试。",
    )
}

fn invalid() -> IpcError {
    IpcError::new(
        "invalid_asset_name",
        "请输入有效文件名；不能使用保留名、非法字符或尾随点与空格。",
    )
}

fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i != 0 => &name[i..],
        _ => "",
    }
}

pub fn rename_asset(
    s: &AppState,
    asset_id: &str,
    expected_name: &str,
    new_stem: &str,
) -> Result<String, IpcError> {
    component_name(new_stem).map_err(|_| invalid())?;
    disk_work(s, |cancel| {
        let row =
            s.db.online_folder_asset(asset_id)?
                .ok_or_else(unavailable)?;
        let (parent, leaf) = split(relative(&row.rel_path)?);
        if leaf.is_empty() || leaf != expected_name {
            return Err(unavailable());
        }
        let mut dir = PinnedDir::root(&mounted(s, &row.root_id)?, &s.data_dir)?;
        dir.descend(parent)?;
        let from = source(&dir, leaf, false, false).map_err(|_| unavailable())?;
        if path_key(&from)? != row.path_key
            || from.file_name().and_then(|v| v.to_str()) != Some(leaf)
        {
            return Err(unavailable());
        }
        let suffix = extension(leaf);
        if suffix.is_empty() && !extension(new_stem).is_empty() {
            return Err(invalid());
        }
        let new_name = format!("{new_stem}{suffix}");
        component_name(&new_name).map_err(|_| invalid())?;
        if new_name == leaf {
            return Ok(new_name);
        }
        let to = dir.path.join(&new_name);
        let target_key = path_key(&to)?;
        let case_only = target_key == row.path_key;
        if !case_only && present(&to).map_err(io_error)? {
            return Err(collision());
        }
        ready(cancel)?;
        #[cfg(windows)]
        let handle = super::rename::open_rename(&from, false).map_err(io_error)?;
        let apply = |old: &Path, new: &Path| -> io::Result<()> {
            #[cfg(windows)]
            {
                let _ = old;
                super::rename::rename_handle(&handle, new)
            }
            #[cfg(not(windows))]
            super::rename::rename(old, new, false)
        };
        let temp = dir
            .path
            .join(format!(".clipex-rename-{}", uuid::Uuid::new_v4()));
        let rename = |old: &Path, new: &Path| -> Result<(), IpcError> {
            if case_only {
                apply(old, &temp).map_err(io_error)?;
                if let Err(err) = apply(&temp, new) {
                    apply(&temp, old).map_err(|_| rollback_error())?;
                    return Err(io_error(err));
                }
                Ok(())
            } else {
                apply(old, new).map_err(io_error)
            }
        };
        rename(&from, &to)?;
        let change = LocationChange {
            asset_id: row.asset_id,
            old_key: row.path_key,
            path_key: target_key,
            rel_path: join(&dir.rel, &new_name),
            missing: false,
        };
        if let Err(err) = s.db.change_locations(&row.root_id, vec![change]) {
            rename(&to, &from).map_err(|_| rollback_error())?;
            return Err(err);
        }
        Ok(new_name)
    })
}
