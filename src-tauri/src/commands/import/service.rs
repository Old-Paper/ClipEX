// 职责：决定拖入的挂载或复制规则，并对受影响的根复用既有索引扫描。
// 输入：已通过原生拖放验证的路径列表、可选绝对目标、应用状态与资产协议门面。
// 输出：累计复制／挂载结果、跳过计数、根 ID 及可显示的失败提示。
use std::{collections::HashSet, path::Path};

use crate::{
    asset_scope::{allow_root, DirectoryAllower},
    media::ignore_rules::is_ignored_path,
    models::{ImportDropResult, IpcError},
    state::AppState,
};

use super::{
    copy::{warn, CopyContext},
    paths::{contains, CheckedPath},
};

#[cfg(all(test, windows))]
#[path = "locked_tests.rs"]
mod locked_tests;

struct Target {
    // Keep both path chains pinned for the duration of copying.
    _root: CheckedPath,
    folder: CheckedPath,
    root_id: String,
    is_root: bool,
}

fn target(state: &AppState, path: &Path) -> Result<Target, IpcError> {
    let target_error = || {
        IpcError::new(
            "import_invalid_target",
            "目标必须是已挂载根内可访问的文件夹。",
        )
    };
    let folder = CheckedPath::open(path, &state.data_dir).map_err(|_| target_error())?;
    if !folder.is_dir || is_ignored_path(&folder.path, true) {
        return Err(target_error());
    }
    for root in state.db.mounted_roots()? {
        if !contains(&root.path_key, &folder.key) {
            continue;
        }
        let mounted = CheckedPath::open(Path::new(&root.display_path), &state.data_dir)
            .map_err(|_| target_error())?;
        if !mounted.is_dir || mounted.key != root.path_key {
            return Err(target_error());
        }
        // The same checks apply to a hit on a visible row and to a drop on the canvas.
        let relative = folder
            .path
            .strip_prefix(&mounted.path)
            .map_err(|_| target_error())?;
        let mut current = mounted.path.clone();
        for component in relative.components() {
            let name = component.as_os_str().to_str().ok_or_else(target_error)?;
            current.push(name);
            if name.starts_with('.') || hidden_or_system(&current).map_err(|_| target_error())? {
                return Err(target_error());
            }
        }
        return Ok(Target {
            _root: mounted,
            is_root: folder.key == root.path_key,
            folder,
            root_id: root.root_id,
        });
    }
    Err(target_error())
}

fn hidden_or_system(path: &Path) -> std::io::Result<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
        Ok(path.symlink_metadata()?.file_attributes() & 0x06 != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(false)
    }
}

pub(super) fn import(
    state: &AppState,
    scope: &impl DirectoryAllower,
    paths: &[String],
    target_dir: Option<&str>,
) -> Result<ImportDropResult, IpcError> {
    let slot = state
        .import_slot
        .try_lock()
        .map_err(|_| IpcError::new("import_busy", "另一项拖入导入正在进行，请稍后重试。"))?;
    let destination = target_dir
        .map(|path| target(state, Path::new(path)))
        .transpose()?;
    let mut mounted: HashSet<_> = state
        .db
        .list_roots()?
        .into_iter()
        .map(|r| r.root_id)
        .collect();
    let mut result = ImportDropResult::default();
    let mut affected = Vec::new();
    let mut seen = HashSet::new();
    let mut target_changed = false;
    let mut sources = Vec::with_capacity(paths.len());
    for path in paths.iter().map(Path::new) {
        // A drop onto the file's own directory only requests a scan of an already
        // authorized root. Never open its bytes, copy it or widen the asset scope.
        if let Some(target) = &destination {
            let under_target = path.parent().and_then(|p| crate::media::paths::path_key(p).ok())
                .is_some_and(|parent| parent == target.folder.key);
            if under_target && path.file_name().is_some_and(|n| super::paths::validate_name(n).is_ok())
                && !is_ignored_path(path, false)
                && path.symlink_metadata().is_ok_and(|m| m.is_file() && super::paths::ordinary(&m).is_ok())
            {
                if let Ok(key) = crate::media::paths::path_key(path) {
                    if seen.insert(key) {
                        target_changed = true;
                        result.in_place += 1;
                    } else {
                        result.skipped += 1;
                    }
                    continue;
                }
            }
        }
        match CheckedPath::inspect(path) {
            Ok(source) if is_ignored_path(&source.path, source.is_dir) => result.skipped += 1,
            Ok(source) => {
                if !source.is_dir && destination.is_none() {
                    return Err(IpcError::new(
                        "import_target_required",
                        "未指定导入目标。请打开目标文件夹后拖到主工作区，或直接拖到左侧目录行。",
                    ));
                }
                if let Err(err) = source.protect_private(&state.data_dir) {
                    skip(&mut result, path, err);
                    continue;
                }
                if seen.insert(source.key.clone()) {
                    // Do not hold handles for the whole drag batch; reopen immediately before use.
                    sources.push((path, source.key, source.is_dir, source.version));
                } else {
                    result.skipped += 1;
                }
            }
            Err(err) => skip(&mut result, path, err),
        }
    }
    for (path, expected, is_dir, version) in sources {
        let source = match CheckedPath::open_source(path, &state.data_dir) {
            Ok(source) if source.key == expected && source.is_dir == is_dir && source.version == version => source,
            Ok(_) => {
                skip(&mut result, path, super::paths::invalid());
                continue;
            }
            Err(err) => {
                skip(&mut result, path, err);
                continue;
            }
        };
        if let Some(target) = &destination {
            if !source.is_dir || !target.is_root {
                let prev = result.copied;
                let mut copier = CopyContext {
                    private: &state.data_dir,
                    result: &mut result,
                };
                if let Err(err) = copier.copy(&source, &target.folder) {
                    copier.skip(path, err);
                }
                target_changed |= result.copied != prev;
                continue;
            }
        }
        match crate::folders::order_sync::mount_root_locked(state, path) {
            Ok(root) if mounted.insert(root.root_id.clone()) => {
                result.mounted += 1;
                result.mounted_root_ids.push(root.root_id.clone());
                affected.push(root.root_id);
            }
            Ok(_) => {
                result.skipped += 1;
                warn(&mut result, path, "此文件夹已挂载。");
            }
            Err(err) => skip(&mut result, path, err),
        }
    }
    if let Some(target) = destination {
        if target_changed {
            affected.push(target.root_id);
        }
    }
    for id in &affected {
        if allow_root(&state.db, &state.data_dir, id, scope).is_err() {
            warn(
                &mut result,
                Path::new(id),
                "暂时无法启用素材预览，请尝试重新扫描。",
            );
        }
    }
    // A completed scan may acquire the import slot to apply historical metadata.
    drop(slot);
    for id in affected {
        let cancel = crate::cancel::CancelToken::new();
        let scan = crate::billfish::scan_and_notify(state, &id, false, &cancel);
        let message = match scan {
            Ok(summary) if summary.complete => continue,
            Ok(_) => "索引扫描未完成，可稍后重新扫描。",
            Err(_) => "暂时无法刷新索引，可稍后重新扫描。",
        };
        warn(&mut result, Path::new(&id), message);
    }
    Ok(result)
}

fn skip(result: &mut ImportDropResult, path: &Path, err: IpcError) {
    let mut copy = CopyContext {
        private: Path::new(""),
        result,
    };
    copy.skip(path, err);
}
