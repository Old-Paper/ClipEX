// 职责：固定挂载内父级，安全运行目录树单级操作及补偿。
// 输入：已验证的目录操作快照、挂载守卫与操作方向。
// 输出：只创建或删除空文件夹，重命名不覆盖任何目标。
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    folders::{
        mutate::{rename_case, updates},
        paths::{present, PinnedDir},
        vault,
    },
    media::paths::path_key,
    models::IpcError,
};

use super::{conflict, valid, Operation};

pub(super) fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

pub(super) fn parent(root: &PinnedDir, rel: &str) -> Result<(PinnedDir, PathBuf), IpcError> {
    valid(rel)?;
    let (dir, leaf) = split(rel);
    let mut pinned = root.clone();
    pinned.descend(dir)?;
    let path = pinned.path.join(leaf);
    Ok((pinned, path))
}

fn exists(root: &PinnedDir, rel: &str) -> Result<bool, IpcError> {
    valid(rel)?;
    let mut pinned = root.clone();
    for part in rel.split('/') {
        if !present(&pinned.path.join(part))? {
            return Ok(false);
        }
        pinned.child(part, false)?;
    }
    Ok(pinned.rel == rel)
}

pub(super) fn rename_ready(root: &PinnedDir, from: &str, to: &str) -> Result<(), IpcError> {
    if !exists(root, from)? {
        return Err(conflict());
    }
    let (_src_parent, source) = parent(root, from)?;
    let (_dst_parent, target) = parent(root, to)?;
    if path_key(&source)? != path_key(&target)? && present(&target)? {
        return Err(conflict());
    }
    Ok(())
}

fn empty(root: &PinnedDir, rel: &str) -> Result<bool, IpcError> {
    let mut dir = root.clone();
    dir.descend(rel)?;
    Ok(fs::read_dir(&dir.path)?.next().is_none())
}

pub(super) fn created_at(
    root: &PinnedDir,
    paths: &[String],
    after: bool,
) -> Result<bool, IpcError> {
    for path in paths {
        if exists(root, path)? != after {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn has_live_rows(
    tx: &Transaction<'_>,
    root_id: &str,
    dir: &Path,
) -> Result<bool, IpcError> {
    let key = path_key(dir)?;
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM locations WHERE root_id=?1 AND missing=0
         AND path_key>=?2 AND path_key<?3)",
        rusqlite::params![root_id, format!("{key}/"), format!("{key}0")],
        |row| row.get(0),
    )?)
}

pub(super) fn matches(
    tx: &Transaction<'_>,
    root: &PinnedDir,
    change: &FolderChange,
    after: bool,
) -> Result<bool, IpcError> {
    match &change.op {
        Operation::Create(paths) => created_at(root, paths, after),
        Operation::ArchiveSidecars(archive) => archive.is_at(tx, root, &change.root_id, after),
        Operation::Rename { from, to, .. } => {
            let (here, other) = if after { (to, from) } else { (from, to) };
            if !exists(root, here)? {
                return Ok(false);
            }
            let (_parent, target) = parent(root, other)?;
            Ok(path_key(&root.path.join(here))? == path_key(&target)? || !present(&target)?)
        }
        Operation::RemoveEmpty(path) => {
            let (_parent, target) = parent(root, path)?;
            if after {
                Ok(!present(&target)?)
            } else {
                Ok(exists(root, path)? && empty(root, path)?)
            }
        }
    }
}

fn change_empty(root: &PinnedDir, rel: &str, create: bool) -> Result<(), IpcError> {
    let (_pin, path) = parent(root, rel)?;
    if create {
        fs::create_dir(&path)?;
    } else {
        if !exists(root, rel)? || !empty(root, rel)? {
            return Err(conflict());
        }
        // remove_dir also atomically rejects a directory that became non-empty.
        fs::remove_dir(&path)?;
    }
    Ok(())
}

pub(super) fn change_created(
    root: &PinnedDir,
    paths: &[String],
    reverse: bool,
) -> Result<(), IpcError> {
    let mut done = Vec::new();
    let steps: Box<dyn Iterator<Item = &String>> = if reverse {
        Box::new(paths.iter().rev())
    } else {
        Box::new(paths.iter())
    };
    for path in steps {
        if let Err(error) = change_empty(root, path, !reverse) {
            for path in done.into_iter().rev() {
                change_empty(root, path, reverse).map_err(|_| rollback_error())?;
            }
            return Err(error);
        }
        done.push(path.as_str());
    }
    Ok(())
}

fn apply(
    root: &PinnedDir,
    change: &FolderChange,
    reverse: bool,
) -> Result<Option<PinnedDir>, IpcError> {
    match &change.op {
        Operation::Create(paths) => change_created(root, paths, reverse)?,
        Operation::ArchiveSidecars(archive) => {
            return archive.apply(root, &change.root_id, reverse)
        }
        Operation::Rename { from, to, .. } => {
            let (from, to) = if reverse { (to, from) } else { (from, to) };
            rename_ready(root, from, to)?;
            let (_src_parent, source) = parent(root, from)?;
            let (_dst_parent, target) = parent(root, to)?;
            rename_case(&source, &target, path_key(&source)? == path_key(&target)?).map_err(
                |e| {
                    if e.code == "folder_rollback_failed" {
                        rollback_error()
                    } else {
                        e
                    }
                },
            )?;
        }
        Operation::RemoveEmpty(path) => change_empty(root, path, reverse)?,
    }
    Ok(None)
}

pub(super) fn rollback_error() -> IpcError {
    IpcError::new(
        "file_rollback_failed",
        "目录操作未能安全回滚；请检查磁盘后重新扫描。",
    )
}

use super::{expected, is_at, root, FolderChange};
use crate::db::folder_index::{change_locations_in, FolderLocation};
use rusqlite::Transaction;

pub(in crate::mcp) struct Applied {
    root: PinnedDir,
    change: FolderChange,
    reverse: bool,
    cleanup: Option<PinnedDir>,
}

impl Applied {
    pub(in crate::mcp) fn commit(self) {
        if let Some(dir) = self.cleanup {
            let _ = vault::remove_empty_entry(dir);
        }
    }

    pub(in crate::mcp) fn rollback(self) -> Result<(), IpcError> {
        if self.reverse {
            if let Operation::ArchiveSidecars(archive) = &self.change.op {
                return archive
                    .rearchive(&self.root, &self.change.root_id)
                    .map_err(|_| rollback_error());
            }
        }
        let cleanup =
            apply(&self.root, &self.change, !self.reverse).map_err(|_| rollback_error())?;
        if let Some(dir) = cleanup {
            let _ = vault::remove_empty_entry(dir);
        }
        Ok(())
    }
}

pub(in crate::mcp) fn apply_change(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FolderChange,
    reverse: bool,
    online: &[String],
) -> Result<Applied, IpcError> {
    if !is_at(tx, data, change, reverse, online)? {
        return Err(conflict());
    }
    let root = root(tx, data, &change.root_id, online)?;
    if let Operation::Rename { from, to, rows } = &change.op {
        let (source, target, index) = if reverse {
            (to, from, expected(rows, from, to)?)
        } else {
            (from, to, rows.clone())
        };
        for missing in [false, true] {
            let locations = index
                .iter()
                .filter(|r| r.missing == missing)
                .map(|r| {
                    Ok(FolderLocation {
                        asset_id: r.id.clone(),
                        root_id: change.root_id.clone(),
                        rel_path: r.rel.clone(),
                        path_key: path_key(&root.path.join(&r.rel))?,
                    })
                })
                .collect::<Result<Vec<_>, IpcError>>()?;
            let updates = updates(locations, source, target, &root.path.join(target), missing)?;
            change_locations_in(tx, &change.root_id, &updates)?;
        }
    }
    let cleanup = apply(&root, change, reverse)?;
    Ok(Applied {
        root,
        change: change.clone(),
        reverse,
        cleanup,
    })
}
