// 职责：创建、重命名、移动、排序和显示已验证的普通文件夹。
// 输入：挂载根与相对路径，及可选的排序锚点。
// 输出：磁盘和索引的路径更新、原子顺序或明确错误。
use std::{fs, path::Path};

use super::{
    disk_work, mounted,
    order::FolderOrder,
    paths::{invalid, join, key, name, present, relative, source, split, suffix, PinnedDir},
    ready,
    rename::rename,
    serialized,
    tree::siblings,
};
use crate::{
    db::folder_index::{FolderLocation, LocationChange},
    media::{ignore_rules::is_ignored_path, paths::path_key},
    models::{FolderMutationResult, IpcError},
    state::AppState,
};

pub fn create_folder(
    s: &AppState,
    root_id: &str,
    parent: &str,
    leaf: &str,
) -> Result<FolderMutationResult, IpcError> {
    name(leaf)?;
    disk_work(s, |cancel| {
        let root = mounted(s, root_id)?;
        let mut dir = PinnedDir::root(&root, &s.data_dir)?;
        dir.descend(parent)?;
        let mut order = FolderOrder::load(&s.data_dir)?;
        let items = siblings(&dir, &order, root_id)?;
        let rel = join(&dir.rel, leaf);
        order.insert(root_id, &dir.rel, &items, leaf, None, &s.device_id)?;
        ready(cancel)?;
        let path = dir.path.join(leaf);
        if present(&path)? {
            return Err(collision());
        }
        fs::create_dir(path).map_err(io_error)?;
        Ok(result(s, &order, rel))
    })
}

pub fn rename_folder(
    s: &AppState,
    root_id: &str,
    rel: &str,
    leaf: &str,
) -> Result<FolderMutationResult, IpcError> {
    name(leaf)?;
    change(s, root_id, rel, split(rel).0, Some(leaf), None)
}

pub fn move_folder(
    s: &AppState,
    root_id: &str,
    rel: &str,
    parent: &str,
    before: Option<&str>,
) -> Result<FolderMutationResult, IpcError> {
    change(s, root_id, rel, parent, None, before)
}

fn change(
    s: &AppState,
    root_id: &str,
    rel: &str,
    target_parent: &str,
    new_name: Option<&str>,
    before: Option<&str>,
) -> Result<FolderMutationResult, IpcError> {
    relative(rel)?;
    if rel.is_empty() {
        return Err(invalid());
    }
    disk_work(s, |cancel| {
        let root = mounted(s, root_id)?;
        let mut parent = PinnedDir::root(&root, &s.data_dir)?;
        let mut target = parent.clone();
        let (old_parent, leaf) = split(rel);
        parent.descend(old_parent)?;
        target.descend(target_parent)?;
        let from = source(&parent, leaf, true, false)?;
        let actual_leaf = from
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(invalid)?;
        let old_rel = join(&parent.rel, actual_leaf);
        let new_leaf = new_name.unwrap_or(actual_leaf);
        let new_rel = join(&target.rel, new_leaf);
        let same_parent = key(&parent.rel) == key(&target.rel);
        if suffix(&key(&old_rel), &key(&target.rel)).is_some() {
            return Err(invalid());
        }
        let to = target.path.join(new_leaf);
        if is_ignored_path(&to, true) {
            return Err(invalid());
        }
        let old_key = path_key(&from)?;
        let new_key = path_key(&to)?;
        let same_location = old_key == new_key;
        let case_only = same_location && old_rel != new_rel;
        if !same_location && present(&to)? {
            return Err(collision());
        }
        let mut order = FolderOrder::load(&s.data_dir)?;
        let items = siblings(&target, &order, root_id)?;
        let anchor = parse_anchor(&target.rel, before)?;
        let reinsert = new_name.is_none() || !same_parent;
        if old_rel != new_rel {
            let mut branch = order.take(root_id, &old_rel, &s.device_id)?;
            if reinsert {
                branch.rank = None;
            }
            order.attach(root_id, &new_rel, branch, &s.device_id)?;
        }
        if reinsert {
            order.insert(root_id, &target.rel, &items, new_leaf, anchor, &s.device_id)?;
        }
        if old_rel == new_rel {
            return Ok(if reinsert {
                result(s, &order, new_rel)
            } else {
                FolderMutationResult {
                    rel_path: new_rel,
                    warning: None,
                }
            });
        }
        let rows = s.db.folder_locations(root_id, &old_key, true, false)?;
        let updates = updates(rows, &old_rel, &new_rel, &to, false)?;
        ready(cancel)?;
        rename_case(&from, &to, case_only)?;
        if let Err(err) = s.db.change_locations(root_id, updates) {
            rename_case(&to, &from, case_only).map_err(|_| rollback_error())?;
            return Err(err);
        }
        Ok(result(s, &order, new_rel))
    })
}

pub(crate) fn rename_case(from: &Path, to: &Path, case_only: bool) -> Result<(), IpcError> {
    if !case_only {
        return rename(from, to, true).map_err(io_error);
    }
    let temp = from
        .parent()
        .ok_or_else(invalid)?
        .join(format!(".clipex-rename-{}", uuid::Uuid::new_v4()));
    rename(from, &temp, true).map_err(io_error)?;
    if let Err(err) = rename(&temp, to, true) {
        rename(&temp, from, true).map_err(|_| rollback_error())?;
        return Err(io_error(err));
    }
    Ok(())
}

pub(crate) fn updates(
    rows: Vec<FolderLocation>,
    old_rel: &str,
    new_rel: &str,
    target: &Path,
    missing: bool,
) -> Result<Vec<LocationChange>, IpcError> {
    let depth = old_rel.split('/').count();
    rows.into_iter()
        .map(|row| {
            let rest = row
                .rel_path
                .split('/')
                .skip(depth)
                .collect::<Vec<_>>()
                .join("/");
            let rel_path = if rest.is_empty() {
                new_rel.to_owned()
            } else {
                join(new_rel, &rest)
            };
            let path_key = path_key(&target.join(rest))?;
            Ok(LocationChange {
                asset_id: row.asset_id,
                old_key: row.path_key,
                rel_path,
                path_key,
                missing,
            })
        })
        .collect()
}

fn parse_anchor<'a>(parent: &str, before: Option<&'a str>) -> Result<Option<&'a str>, IpcError> {
    before
        .map(|rel| {
            relative(rel)?;
            let (path, n) = split(rel);
            if key(path) != key(parent) || n.is_empty() {
                return Err(invalid());
            }
            Ok(n)
        })
        .transpose()
}

pub fn reorder_folder(
    s: &AppState,
    root_id: &str,
    rel: &str,
    target: &str,
    after: bool,
) -> Result<(), IpcError> {
    relative(rel)?;
    relative(target)?;
    let (p, leaf) = split(rel);
    let (target_parent, target_leaf) = split(target);
    if leaf.is_empty() || target_leaf.is_empty() || key(p) != key(target_parent) {
        return Err(invalid());
    }
    serialized(s, || {
        let root = mounted(s, root_id)?;
        let mut parent = PinnedDir::root(&root, &s.data_dir)?;
        parent.descend(p)?;
        let mut order = FolderOrder::load(&s.data_dir)?;
        let mut items = siblings(&parent, &order, root_id)?;
        if !items.iter().any(|s| key(s) == key(leaf)) {
            return Err(invalid());
        }
        if key(leaf) == key(target_leaf) {
            return Ok(());
        }
        items.retain(|s| key(s) != key(leaf));
        let index = items
            .iter()
            .position(|s| key(s) == key(target_leaf))
            .ok_or_else(invalid)?;
        let before = items.get(index + usize::from(after)).map(String::as_str);
        order.insert(root_id, &parent.rel, &items, leaf, before, &s.device_id)?;
        order.save(&s.data_dir)
    })
}

pub fn reveal_folder(s: &AppState, root_id: &str, rel: &str) -> Result<(), IpcError> {
    let root = mounted(s, root_id)?;
    let mut dir = PinnedDir::root(&root, &s.data_dir)?;
    dir.descend(rel)?;
    crate::external::reveal_verified_folder(&dir.path)
}

pub(super) fn result(s: &AppState, order: &FolderOrder, rel_path: String) -> FolderMutationResult {
    FolderMutationResult {
        rel_path,
        warning: order.save(&s.data_dir).err().map(|err| err.message),
    }
}

pub(super) fn collision() -> IpcError {
    IpcError::new(
        "destination_exists",
        "目标已有同名文件或文件夹，未覆盖现有内容。",
    )
}

pub(super) fn io_error(err: std::io::Error) -> IpcError {
    if err.kind() == std::io::ErrorKind::AlreadyExists
        || matches!(err.raw_os_error(), Some(80 | 183))
    {
        collision()
    } else {
        IpcError::from(err)
    }
}

pub(super) fn rollback_error() -> IpcError {
    IpcError::new(
        "folder_rollback_failed",
        "无法撤销磁盘变更。请勿覆盖现有内容；检查磁盘状态后重新扫描。",
    )
}
