// 职责：同卷回收、无覆盖恢复及确认后永久清理受管条目。
// 输入：挂载根、在线素材/文件夹身份与显式清理确认。
// 输出：原位置关联保留的物理回收、恢复路径与逐项警告。
use std::{collections::HashSet, fs, io, time::SystemTime};

use super::{
    disk_work, mounted,
    mutate::{io_error, rollback_error, updates},
    order::FolderOrder,
    paths::{invalid, join, relative, source, split, timestamp, PinnedDir},
    ready,
    rename::rename,
    vault::{self, Association, Metadata, PAYLOAD},
};
use crate::{
    cancel::CancelToken,
    db::MediaRoot,
    media::paths::path_key,
    models::{IpcError, TrashEntry, TrashKind, TrashMutationResult},
    state::AppState,
};

pub fn trash_folder(
    s: &AppState,
    root_id: &str,
    rel: &str,
) -> Result<TrashMutationResult, IpcError> {
    disk_work(s, |cancel| {
        archive(
            s,
            &mounted(s, root_id)?,
            rel,
            TrashKind::Folder,
            None,
            cancel,
        )
    })
}

pub fn trash_assets(s: &AppState, asset_ids: Vec<String>) -> Result<TrashMutationResult, IpcError> {
    if asset_ids.len() > 1000 {
        return Err(IpcError::new(
            "selection_too_large",
            "一次最多回收 1000 项素材。",
        ));
    }
    disk_work(s, |cancel| {
        let mut done = TrashMutationResult::default();
        let mut seen = HashSet::new();
        for id in asset_ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Err(err) = ready(cancel) {
                done.warnings.push(err.message);
                break;
            }
            let one = (|| {
                let row = s
                    .db
                    .online_folder_asset(&id)?
                    .ok_or_else(|| IpcError::new("asset_not_found", "素材未在线，无法回收。"))?;
                let root = mounted(s, &row.root_id)?;
                archive(s, &root, &row.rel_path, TrashKind::Asset, Some(&id), cancel)
            })();
            aggregate(&mut done, one, &id);
        }
        Ok(done)
    })
}

fn archive(
    s: &AppState,
    root: &MediaRoot,
    rel: &str,
    kind: TrashKind,
    id: Option<&str>,
    cancel: &CancelToken,
) -> Result<TrashMutationResult, IpcError> {
    relative(rel)?;
    let (parent_rel, leaf) = split(rel);
    if leaf.is_empty() {
        return Err(invalid());
    }
    let checked = PinnedDir::root(root, &s.data_dir)?;
    let mut parent = checked.clone();
    parent.descend(parent_rel)?;
    let directory = kind == TrashKind::Folder;
    let from = source(&parent, leaf, directory, false)?;
    let rel = join(
        &parent.rel,
        from.file_name()
            .and_then(|x| x.to_str())
            .ok_or_else(invalid)?,
    );
    let rows =
        s.db.folder_locations(&root.root_id, &path_key(&from)?, directory, false)?;
    if let Some(id) = id {
        if rows.len() != 1 || rows[0].asset_id != id {
            return Err(invalid());
        }
    }
    let mut order = FolderOrder::load(&s.data_dir)?;
    let branch = if directory {
        order.take(&root.root_id, &rel, &s.device_id)?
    } else {
        Default::default()
    };
    let entry = Metadata {
        version: 1,
        root_id: root.root_id.clone(),
        trash_id: uuid::Uuid::new_v4().to_string(),
        original_rel_path: rel.clone(),
        kind,
        trashed_at: timestamp(SystemTime::now()).ok_or_else(invalid)?,
        assets: rows
            .iter()
            .map(|row| Association {
                asset_id: row.asset_id.clone(),
                rel_path: row.rel_path.clone(),
                ..Association::default()
            })
            .collect(),
        order: branch,
        ..Metadata::default()
    };
    ready(cancel)?;
    let mut vault = vault::vault(checked, true)?.ok_or_else(invalid)?;
    fs::create_dir(vault.path.join(&entry.trash_id)).map_err(io_error)?;
    vault.child(&entry.trash_id, true)?;
    if let Err(err) = entry.save(&vault.path) {
        let dir = vault.path.clone();
        drop(vault);
        let _ = fs::remove_dir(dir);
        return Err(err);
    }
    let target = vault.path.join(PAYLOAD);
    let archived_rel = join(&vault.rel, PAYLOAD);
    let changes = updates(rows, &rel, &archived_rel, &target, true)?;
    if let Err(err) =
        ready(cancel).and_then(|()| rename(&from, &target, directory).map_err(io_error))
    {
        let _ = vault::remove_empty_entry(vault);
        return Err(err);
    }
    if let Err(err) = s.db.change_locations(&root.root_id, changes) {
        rename(&target, &from, directory).map_err(|_| rollback_error())?;
        let _ = vault::remove_empty_entry(vault);
        return Err(err);
    }
    let warning = if directory {
        order.save(&s.data_dir).err()
    } else {
        None
    };
    Ok(TrashMutationResult {
        affected: 1,
        warnings: warning.into_iter().map(|err| err.message).collect(),
    })
}

pub fn list_trash(s: &AppState) -> Result<Vec<TrashEntry>, IpcError> {
    let mut entries = Vec::new();
    for root in s.db.mounted_roots()? {
        let Ok(checked) = PinnedDir::root(&root, &s.data_dir) else {
            continue;
        };
        let Ok(Some(vault)) = vault::vault(checked, false) else {
            continue;
        };
        for id in vault::ids(&vault)? {
            if let Ok((_, meta)) = vault::open(&vault, &root.root_id, &id) {
                entries.push(meta.view());
            }
        }
    }
    entries.sort_by(|a, b| {
        b.trashed_at
            .cmp(&a.trashed_at)
            .then_with(|| a.trash_id.cmp(&b.trash_id))
    });
    Ok(entries)
}

pub fn delete_trash(
    s: &AppState,
    root_id: &str,
    id: &str,
    confirmed: bool,
) -> Result<TrashMutationResult, IpcError> {
    require_confirmation(confirmed)?;
    disk_work(s, |cancel| {
        let root = mounted(s, root_id)?;
        let vault =
            vault::vault(PinnedDir::root(&root, &s.data_dir)?, false)?.ok_or_else(not_found)?;
        purge(&vault, root_id, id, cancel)
    })
}

pub fn clear_trash(s: &AppState, confirmed: bool) -> Result<TrashMutationResult, IpcError> {
    require_confirmation(confirmed)?;
    disk_work(s, |cancel| {
        let mut outcome = TrashMutationResult::default();
        for root in s.db.mounted_roots()? {
            let vault =
                PinnedDir::root(&root, &s.data_dir).and_then(|root| vault::vault(root, false));
            let vault = match vault {
                Ok(Some(vault)) => vault,
                Ok(None) => continue,
                Err(err) => {
                    outcome
                        .warnings
                        .push(format!("{}：{}", root.display_path, err.message));
                    continue;
                }
            };
            for id in vault::ids(&vault)? {
                if let Err(err) = ready(cancel) {
                    outcome.warnings.push(err.message);
                    return Ok(outcome);
                }
                aggregate(&mut outcome, purge(&vault, &root.root_id, &id, cancel), &id);
            }
        }
        Ok(outcome)
    })
}

fn purge(
    vault: &PinnedDir,
    root_id: &str,
    id: &str,
    cancel: &CancelToken,
) -> Result<TrashMutationResult, IpcError> {
    let (dir, meta) = vault::open(vault, root_id, id)?;
    let payload = dir.path.join(PAYLOAD);
    ready(cancel)?;
    // Rust's Windows remove_dir_all uses handle-relative traversal and never follows reparse points.
    (if meta.directory() {
        fs::remove_dir_all(&payload)
    } else {
        fs::remove_file(&payload)
    })
    .map_err(io_error)?;
    let warning = vault::remove_empty_entry(dir)
        .err()
        .filter(|err| err.kind() != io::ErrorKind::NotFound);
    Ok(TrashMutationResult {
        affected: 1,
        warnings: warning.into_iter().map(|err| err.to_string()).collect(),
    })
}

fn aggregate(out: &mut TrashMutationResult, next: Result<TrashMutationResult, IpcError>, id: &str) {
    match next {
        Ok(next) => {
            out.affected = out.affected.saturating_add(next.affected);
            out.warnings.extend(next.warnings);
        }
        Err(err) => out.warnings.push(format!("{id}：{}", err.message)),
    }
}

fn require_confirmation(confirmed: bool) -> Result<(), IpcError> {
    if !confirmed {
        return Err(IpcError::new(
            "confirmation_required",
            "永久删除前必须明确确认。",
        ));
    }
    Ok(())
}

pub(super) fn not_found() -> IpcError {
    IpcError::new("trash_not_found", "未找到回收条目。")
}
