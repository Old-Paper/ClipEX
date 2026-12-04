// 职责：校验和导入用户选择的挂载目标并刷新素材索引。
// 输入：冲突候选散列、私有备份、目标挂载根与取消令牌。
// 输出：经验证的目标文件及增量索引结果。
use super::super::{leaf, parent, relative};
use super::{collision, disk, stale, Conflict};
use crate::{
    cancel::CancelToken,
    db::MediaRoot,
    folders::paths::PinnedDir,
    media,
    models::{IpcError, SyncMediaConflictChoice as Choice},
    state::AppState,
    sync::transfer::provider_error,
};
use std::path::{Path, PathBuf};

pub(super) type Output<'a> = (String, &'a str);

pub(super) fn outputs<'a>(
    item: &'a Conflict,
    id: &str,
    choice: Choice,
) -> Result<Vec<Output<'a>>, IpcError> {
    let original = if choice == Choice::KeepRemote {
        &item.remote_hash
    } else {
        &item.local_hash
    };
    let mut result = vec![(item.base.clone(), original.as_str())];
    if choice == Choice::KeepBoth {
        let (stem, ext) = leaf(&item.base).rsplit_once('.').ok_or_else(stale)?;
        let alternate = format!("{stem}.clipex-kept-remote-{}.{ext}", &id[..12]);
        let name = crate::folders::paths::join(parent(&item.base), &alternate);
        if !relative(&name) {
            return Err(IpcError::new(
                "sync_invalid_path",
                "保留双方所需的文件名过长或不受支持。",
            ));
        }
        result.push((name, item.remote_hash.as_str()));
    }
    Ok(result)
}

pub(super) fn preflight_mount(
    state: &AppState,
    root: &Path,
    outputs: &[Output<'_>],
    local: &str,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    for (index, (path, digest)) in outputs.iter().enumerate() {
        let dest = root.join(path);
        let sidecars = state.settings.read().unwrap().ignore_sidecar_files;
        if media::ignore_rules::ignored_at(&dest, false, sidecars, root) {
            return Err(IpcError::new(
                "sync_invalid_path",
                "此目录或文件不参与素材索引。",
            ));
        }
        let Some(target) = disk::existing_parent(root, path).map_err(provider_error)? else {
            continue;
        };
        if target
            .hash(cancel)
            .map_err(provider_error)?
            .as_deref()
            .is_some_and(|hash| hash != *digest && !(index == 0 && hash == local))
        {
            return Err(collision());
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn publish_mounted(
    state: &AppState,
    root: &MediaRoot,
    root_path: &Path,
    outputs: &[Output<'_>],
    local_hash: &str,
    local: &disk::Target,
    remote: &disk::Target,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    let paths: Vec<PathBuf> = {
        let _import = state
            .import_slot
            .try_lock()
            .map_err(|_| IpcError::new("sync_busy", "素材库正在整理，请重试。"))?;
        let current = state
            .db
            .get_root(&root.root_id)?
            .filter(|item| item.path_key == root.path_key)
            .ok_or_else(stale)?;
        let _mount = PinnedDir::root(&current, &state.data_dir).map_err(|_| stale())?;
        preflight_mount(state, root_path, outputs, local_hash, cancel)?;
        let mut paths = Vec::new();
        for (index, (name, hash)) in outputs.iter().enumerate() {
            let target = disk::target(root_path, name, true).map_err(provider_error)?;
            let backup = if *hash == local_hash { local } else { remote };
            if index == 0
                && *hash != local_hash
                && target.hash(cancel).map_err(provider_error)?.as_deref() == Some(local_hash)
            {
                target
                    .replace_verified(backup, local_hash, hash, cancel)
                    .map_err(provider_error)?;
            } else {
                target
                    .publish(backup, hash, cancel)
                    .map_err(provider_error)?;
            }
            paths.push(target.path.clone());
        }
        paths
    };
    for path in paths {
        media::live_index::index_filed(state, &path, &root.root_id, cancel)?;
    }
    Ok(())
}
