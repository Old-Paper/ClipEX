// 职责：固定媒体原件的普通目录链，并执行忽略规则检查。
// 输入：挂载根、素材相对路径和应用状态。
// 输出：可在读取期间保留的目录守卫与安全路径。
use crate::{
    db::MediaRoot,
    folders::paths::{relative as validate_relative, PinnedDir},
    state::AppState,
};

use super::super::{ignore_rules, walk::ignore_live_path};

pub(in crate::media) fn pinned_source(
    root: &MediaRoot,
    relative: &str,
    state: &AppState,
) -> Result<Option<(PinnedDir, std::path::PathBuf)>, crate::models::IpcError> {
    let Ok(relative) = validate_relative(relative) else {
        return Ok(None);
    };
    let mut dir = match PinnedDir::root(root, &state.data_dir) {
        Ok(dir) => dir,
        Err(err) if err.code == "io_error" => return Err(err),
        Err(_) => return Ok(None),
    };
    let root_path = dir.path.clone();
    let (parent, leaf_name) = relative.rsplit_once('/').unwrap_or(("", relative));
    if leaf_name.is_empty() {
        return Ok(None);
    }
    for component in parent.split('/').filter(|s| !s.is_empty()) {
        match dir.child(component, false) {
            Ok(()) => {}
            Err(err) if err.code == "io_error" => return Err(err),
            Err(_) => return Ok(None),
        }
    }
    let source = dir.path.join(leaf_name);
    let ignore_sidecars = state.settings.read().unwrap().ignore_sidecar_files;
    if ignore_live_path(&source, ignore_sidecars)
        || ignore_rules::ignored_at(&source, false, ignore_sidecars, &root_path)
    {
        return Ok(None);
    }
    Ok(Some((dir, source)))
}
