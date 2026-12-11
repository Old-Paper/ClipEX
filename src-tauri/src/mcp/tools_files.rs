// 职责：应用及撤销同库文件整理、评级与备注变更。
// 输入：在线挂载、写事务与精确快照。
// 输出：提交前补偿守卫，冲突时不覆盖目标。
mod disk;
mod plan;
mod sidecars;
mod state;

use self::{
    disk::{check_rel, open, parent, split, Movement},
    plan::name_check,
    state::{conflict, Item},
};
use super::{
    tool_error::ToolError,
    tools_folders::{move_dirs, move_dirs_at},
};
use crate::{
    folders::paths::{present, PinnedDir},
    models::IpcError,
};
pub(super) use disk::{open as open_identity, Identity};
pub(super) use plan::plan;
use rusqlite::Transaction;
pub(super) use state::FileChange;
use std::{collections::HashSet, fs, path::Path};

fn verify(tx: &Transaction<'_>, item: &Item, after: bool) -> Result<bool, IpcError> {
    let (root, current) = state::read(tx, &item.id)?;
    let expected = item.expected(after);
    Ok(root == item.root
        && current.rel == expected.rel
        && current.key == expected.key
        && (item.before.stars == item.after.stars || current.stars == expected.stars)
        && (item.before.note == item.after.note || current.note == expected.note))
}

pub(super) fn is_at(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FileChange,
    after: bool,
    online: &[String],
) -> Result<bool, IpcError> {
    for item in &change.items {
        if !verify(tx, item, after)? {
            return Ok(false);
        }
        let pinned = PinnedDir::root(&state::root(tx, &item.root, online)?, data)
            .map_err(|_| conflict(&item.id))?;
        let (dir, leaf) = split(&item.expected(after).rel);
        let src = parent(pinned.clone(), dir, false).map_err(|_| conflict(&item.id))?;
        if open(&src.path.join(leaf), false, &item.id)?.1 != item.file {
            return Ok(false);
        }
        if item.before.rel != item.after.rel {
            let (other, leaf) = split(&item.expected(!after).rel);
            let dest = parent(pinned, other, true)?;
            if (!dest.missing && present(&dest.path.join(leaf))?)
                || !sidecars::is_at(item, &src, &dest, after)?
            {
                return Ok(false);
            }
        }
    }
    if let Some(root) = dirs_root(tx, data, change, online)? {
        return move_dirs_at(&root, &change.created_dirs, after);
    }
    Ok(true)
}

fn dirs_root(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FileChange,
    online: &[String],
) -> Result<Option<PinnedDir>, IpcError> {
    if change.created_dirs.is_empty() {
        return Ok(None);
    }
    let first = change.items.first().ok_or_else(|| conflict(""))?;
    PinnedDir::root(&state::root(tx, &first.root, online)?, data).map(Some)
}

pub(super) fn check_cleanup(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FileChange,
    online: &[String],
) -> Result<(), IpcError> {
    let Some(root) = dirs_root(tx, data, change, online)? else {
        return Ok(());
    };
    let paths: HashSet<_> = change
        .created_dirs
        .iter()
        .map(String::as_str)
        .chain(change.items.iter().map(|i| i.after.rel.as_str()))
        .chain(
            change
                .items
                .iter()
                .flat_map(|i| i.sidecars.iter().map(|sidecar| sidecar.after.as_str())),
        )
        .collect();
    for rel in &change.created_dirs {
        let mut dir = root.clone();
        dir.descend(rel)?;
        for child in fs::read_dir(&dir.path)? {
            let child = child?.file_name();
            let allowed = child.to_str().is_some_and(|leaf| {
                paths.contains(crate::folders::paths::join(rel, leaf).as_str())
            });
            if !allowed {
                return Err(IpcError::new(
                    "mcp_move_dir_not_empty",
                    "移动批次新建的目录包含其他内容，无法撤销。",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FileChange,
    reverse: bool,
    online: &[String],
) -> Result<AppliedFiles, ToolError> {
    let mut guard = AppliedFiles {
        steps: Vec::new(),
        completed: 0,
        dir_change: None,
    };
    let dirs = dirs_root(tx, data, change, online)?;
    let result = (|| -> Result<(), ToolError> {
        if let Some(root) = dirs.as_ref().filter(|_| !reverse) {
            move_dirs(root, &change.created_dirs, false)?;
            guard.dir_change = Some((root.clone(), change.created_dirs.clone(), false));
        }
        for item in &change.items {
            if !verify(tx, item, reverse)? {
                return Err(conflict(&item.id).into());
            }
            let pinned = PinnedDir::root(&state::root(tx, &item.root, online)?, data)
                .map_err(|_| conflict(&item.id))?;
            let from = item.expected(reverse);
            let to = item.expected(!reverse);
            check_rel(&from.rel)?;
            check_rel(&to.rel)?;
            let (from_dir, from_leaf) = split(&from.rel);
            let (to_dir, to_leaf) = split(&to.rel);
            name_check(from_leaf, Some(to_leaf))?;
            let src = parent(pinned.clone(), from_dir, false).map_err(|_| conflict(&item.id))?;
            let from_path = src.path.join(from_leaf);
            let (file, identity) = open(&from_path, from.rel != to.rel, &item.id)?;
            if identity != item.file {
                return Err(conflict(&item.id).into());
            }
            if from.rel != to.rel {
                state::target_free(tx, &to.key, &item.id)?;
                let dest = parent(pinned, to_dir, false).map_err(|_| conflict(&item.id))?;
                let to_path = dest.path.join(to_leaf);
                if present(&to_path)? {
                    return Err(conflict(&item.id).into());
                }
                sidecars::steps(tx, item, &src, &dest, reverse, &mut guard.steps)?;
                guard.steps.push(Movement {
                    id: item.id.clone(),
                    file,
                    from: from_path,
                    to: to_path,
                    from_pin: Some(src),
                    _to_pin: dest,
                    sidecar_paths: None,
                });
            }
            state::write(tx, item, reverse)?;
        }
        for step in &guard.steps {
            step.run(false).map_err(|error| match &step.sidecar_paths {
                Some((from, to)) => sidecars::apply_error(&step.id, (from, to)),
                None => error.into(),
            })?;
            guard.completed += 1;
        }
        if let Some(root) = dirs.as_ref().filter(|_| reverse) {
            // Release source-directory pins but retain each original file handle for compensation.
            for step in &mut guard.steps {
                step.from_pin.take();
            }
            move_dirs(root, &change.created_dirs, true)?;
            guard.dir_change = Some((root.clone(), change.created_dirs.clone(), true));
        }
        Ok(())
    })();
    if let Err(error) = result {
        guard.rollback()?;
        return Err(error);
    }
    Ok(guard)
}

pub(super) struct AppliedFiles {
    steps: Vec<Movement>,
    completed: usize,
    dir_change: Option<(PinnedDir, Vec<String>, bool)>,
}

impl AppliedFiles {
    pub(super) fn commit(mut self) {
        self.completed = 0;
        self.dir_change = None;
    }
    pub(super) fn rollback(mut self) -> Result<(), IpcError> {
        self.reverse()
    }
    fn reverse(&mut self) -> Result<(), IpcError> {
        let mut failed = Vec::new();
        let dirs = self.dir_change.take();
        if let Some((root, paths, true)) = &dirs {
            move_dirs(root, paths, false).map_err(|_| dir_rollback_error())?;
        }
        for step in self.steps[..std::mem::take(&mut self.completed)]
            .iter()
            .rev()
        {
            if step.run(true).is_err() {
                failed.push(step.id.as_str());
            }
        }
        if failed.is_empty() {
            self.steps.clear();
            if let Some((root, paths, false)) = dirs {
                move_dirs(&root, &paths, true).map_err(|_| dir_rollback_error())?;
            }
            Ok(())
        } else {
            Err(IpcError::new(
                "file_rollback_failed",
                format!("原位冲突导致补偿未完成，未覆盖文件：{}", failed.join("、")),
            ))
        }
    }
}

impl Drop for AppliedFiles {
    fn drop(&mut self) {
        let _ = self.reverse();
    }
}

fn dir_rollback_error() -> IpcError {
    IpcError::new("file_rollback_failed", "无法恢复移动批次的目录状态。")
}
