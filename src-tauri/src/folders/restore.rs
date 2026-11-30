// 职责：恢复回收条目，校验关联并在原位置冲突时分配无覆盖后缀。
// 输入：挂载根和回收 UUID、SQLite 位置、磁盘元数据。
// 输出：恢复后的相对路径，及索引复扫或清理告警。
use super::{
    disk_work, mounted,
    mutate::{io_error, result, rollback_error, updates},
    order::FolderOrder,
    paths::{join, key, present, split, PinnedDir},
    ready,
    rename::rename,
    trash::not_found,
    vault::{self, PAYLOAD},
};
use crate::{
    media::paths::path_key,
    models::{FolderMutationResult, IpcError},
    state::AppState,
};
use std::path::Path;

pub fn restore_trash(
    s: &AppState,
    root_id: &str,
    id: &str,
) -> Result<FolderMutationResult, IpcError> {
    let mut outcome = disk_work(s, |cancel| {
        let root = mounted(s, root_id)?;
        let checked = PinnedDir::root(&root, &s.data_dir)?;
        let vault = vault::vault(checked.clone(), false)?.ok_or_else(not_found)?;
        let (dir, meta) = vault::open(&vault, root_id, id)?;
        let directory = meta.directory();
        let (parent_rel, leaf) = split(&meta.original_rel_path);
        let mut parent = checked;
        parent.descend(parent_rel).map_err(|_| {
            IpcError::new(
                "restore_parent_missing",
                "原父级目录不可用；请先还原或重新创建该目录。",
            )
        })?;
        let archived_rel = join(&dir.rel, PAYLOAD);
        let from = dir.path.join(PAYLOAD);
        let rows =
            s.db.folder_locations(root_id, &path_key(&from)?, directory, true)?;
        let associations = meta
            .assets
            .iter()
            .map(|a| (a.asset_id.as_str(), a.rel_path.as_str()))
            .collect::<std::collections::HashMap<_, _>>();
        let depth = meta.original_rel_path.split('/').count();
        let archived_depth = archived_rel.split('/').count();
        if rows.len() != associations.len()
            || rows.iter().any(|row| {
                let original = associations.get(row.asset_id.as_str());
                let tail = |value: &str, count| {
                    key(&value.split('/').skip(count).collect::<Vec<_>>().join("/"))
                };
                original.is_none_or(|original| {
                    tail(original, depth) != tail(&row.rel_path, archived_depth)
                })
            })
        {
            return Err(IpcError::new(
                "trash_identity_mismatch",
                "回收记录与素材索引不一致，未还原。",
            ));
        }
        let leaf = available_name(s, root_id, &parent.path, leaf, directory)?;
        let rel = join(&parent.rel, &leaf);
        let target = parent.path.join(&leaf);
        let changes = updates(rows, &archived_rel, &rel, &target, false)?;
        let mut order = if directory {
            Some(FolderOrder::load(&s.data_dir)?)
        } else {
            None
        };
        if let Some(order) = &mut order {
            order.attach(root_id, &rel, meta.order, &s.device_id)?;
        }
        ready(cancel)?;
        rename(&from, &target, directory).map_err(io_error)?;
        if let Err(err) = s.db.change_locations(root_id, changes) {
            rename(&target, &from, directory).map_err(|_| rollback_error())?;
            return Err(err);
        }
        let cleaned = vault::remove_empty_entry(dir);
        let mut outcome = if let Some(order) = order {
            result(s, &order, rel)
        } else {
            FolderMutationResult {
                rel_path: rel,
                warning: None,
            }
        };
        if cleaned.is_err() {
            outcome.warning = Some(format!(
                "{}已还原，但未能移除回收记录。",
                outcome.warning.unwrap_or_default()
            ));
        }
        Ok(outcome)
    })?;
    let scan = s
        .guard
        .begin_work()
        .and_then(|work| crate::media::scan_root(s, root_id, false, &work.cancel));
    let warning = match scan {
        Ok(summary) if summary.complete => None,
        Ok(_) => Some("已还原，但索引复扫未完成；可稍后手动复扫。".to_owned()),
        Err(err) => Some(format!("已还原，但索引复扫未完成：{}", err.message)),
    };
    if let Some(warning) = warning {
        outcome.warning = Some(
            outcome
                .warning
                .take()
                .map_or_else(|| warning.clone(), |prior| format!("{prior} {warning}")),
        );
    }
    Ok(outcome)
}

fn available_name(
    s: &AppState,
    root_id: &str,
    dir: &Path,
    leaf: &str,
    directory: bool,
) -> Result<String, IpcError> {
    let (stem, ext) = if directory {
        (leaf, "")
    } else {
        leaf.rsplit_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .map_or((leaf, ""), |(stem, ext)| {
                (stem, &leaf[stem.len()..stem.len() + ext.len() + 1])
            })
    };
    for i in 0..10000 {
        let name = if i == 0 {
            leaf.to_owned()
        } else {
            format!("{stem} ({i}){ext}")
        };
        let path = dir.join(&name);
        if present(&path)? {
            continue;
        }
        if s.db
            .folder_locations(root_id, &path_key(&path)?, directory, false)?
            .is_empty()
        {
            return Ok(name);
        }
    }
    Err(super::mutate::collision())
}
