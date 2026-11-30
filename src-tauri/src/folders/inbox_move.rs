// 职责：将在线素材安全移往同库目录，保持素材 UUID 和所有元数据。
// 输入：挂载根 UUID、素材 UUID 列表、目标相对目录与可选来源限制。
// 输出：移动条数；任何失败均尝试逆序撤销已完成的文件重命名。
use std::{collections::HashSet, path::PathBuf};

use super::{
    disk_work, inbox::UNCATEGORIZED_DIR, mounted,
    mutate::{collision, io_error, rollback_error},
    paths::{invalid, join, key, present, relative, source, split, PinnedDir},
    ready, rename::rename,
};
use crate::{
    db::folder_index::LocationChange, media::paths::path_key, models::{AssetMoveReplay, IpcError}, state::AppState,
};

struct Move {
    from: PathBuf,
    to: PathBuf,
    location: LocationChange,
    receipt: AssetMoveReplay,
    _parents: (PinnedDir, PinnedDir),
}

pub fn move_uncategorized_assets(
    s: &AppState,
    root_id: &str,
    asset_ids: &[String],
    target_rel_dir: &str,
) -> Result<u32, IpcError> {
    move_assets(s, root_id, asset_ids, target_rel_dir, true)
}

pub fn move_assets_to_subfolder(
    s: &AppState,
    root_id: &str,
    asset_ids: &[String],
    target_rel_dir: &str,
) -> Result<u32, IpcError> {
    if target_rel_dir.is_empty() {
        return Err(invalid());
    }
    move_assets(s, root_id, asset_ids, target_rel_dir, false)
}

fn move_assets(
    s: &AppState, root_id: &str, asset_ids: &[String], target: &str, inbox_only: bool,
) -> Result<u32, IpcError> {
    let receipts = move_assets_recorded(s, root_id, asset_ids, target, inbox_only)?;
    Ok(receipts.len() as u32)
}

pub fn move_assets_recorded(
    s: &AppState, root_id: &str, ids: &[String], target: &str, inbox_only: bool,
) -> Result<Vec<AssetMoveReplay>, IpcError> {
    let requests = ids.iter().map(|id| (id.as_str(), None, target));
    apply(s, root_id, requests, inbox_only)
}

pub fn replay_asset_moves(
    s: &AppState, root_id: &str, moves: &[AssetMoveReplay], reverse: bool,
) -> Result<(), IpcError> {
    let mut requests = Vec::new();
    for item in moves {
        let (from, to) = if reverse { (&item.after, &item.before) } else { (&item.before, &item.after) };
        let (_, src_name) = split(relative(from)?);
        let (dest, dst_name) = split(relative(to)?);
        if src_name != dst_name { return Err(invalid()); }
        requests.push((item.asset_id.as_str(), Some(from.as_str()), dest));
    }
    apply(s, root_id, requests.into_iter(), false).map(|_| ())
}

fn apply<'a>(
    s: &AppState, root_id: &str,
    requests: impl ExactSizeIterator<Item = (&'a str, Option<&'a str>, &'a str)>,
    inbox_only: bool,
) -> Result<Vec<AssetMoveReplay>, IpcError> {
    if !(1..=200).contains(&requests.len()) {
        return Err(IpcError::new("invalid_selection", "请选择 1 至 200 项素材。"));
    }
    disk_work(s, |cancel| {
        let root = PinnedDir::root(&mounted(s, root_id)?, &s.data_dir)?;
        let mut seen = HashSet::new();
        let mut targets = HashSet::new();
        let mut moves = Vec::new();
        for (id, expected, target) in requests.filter(|(id, _, _)| seen.insert(*id)) {
            let unavailable = || not_available(inbox_only);
            let row = s.db.online_folder_asset(id)?.ok_or_else(unavailable)?;
            let (parent, leaf) = split(relative(&row.rel_path)?);
            if row.root_id != root_id || leaf.is_empty() || (inbox_only && parent != UNCATEGORIZED_DIR)
                || expected.is_some_and(|path| path != row.rel_path)
            {
                return Err(unavailable());
            }
            let mut pinned = root.clone();
            pinned.descend(parent)?;
            let mut dest = root.clone();
            dest.descend(target)?;
            if pinned.path == dest.path || (inbox_only && key(&dest.rel) == key(UNCATEGORIZED_DIR)) {
                return Err(IpcError::new("same_folder", "素材已在此文件夹。"));
            }
            let from = source(&pinned, leaf, false, false)?;
            if path_key(&from)? != row.path_key { return Err(unavailable()); }
            let actual_name = from.file_name().and_then(|v| v.to_str()).ok_or_else(invalid)?;
            let to = dest.path.join(actual_name);
            let target_key = path_key(&to)?;
            if !targets.insert(target_key.clone()) || present(&to)? { return Err(collision()); }
            let after = join(&dest.rel, actual_name);
            let receipt = AssetMoveReplay { asset_id: row.asset_id.clone(), before: row.rel_path, after: after.clone() };
            let location = LocationChange {
                asset_id: row.asset_id, old_key: row.path_key, path_key: target_key, rel_path: after, missing: false,
            };
            moves.push(Move { from, to, location, receipt, _parents: (pinned, dest) });
        }
        commit(s, root_id, moves, || ready(cancel))
    })
}

fn commit(
    s: &AppState, root_id: &str, moves: Vec<Move>, ready: impl Fn() -> Result<(), IpcError>,
) -> Result<Vec<AssetMoveReplay>, IpcError> {
    let mut completed = Vec::with_capacity(moves.len());
    let result = (|| {
        let mut changes = Vec::with_capacity(moves.len());
        for item in &moves {
            ready()?;
            rename(&item.from, &item.to, false).map_err(io_error)?;
            completed.push((&item.from, &item.to));
            changes.push(item.location.clone());
        }
        s.db.change_locations(root_id, changes)
    })();
    if let Err(err) = result {
        let mut reversed = true;
        for (from, to) in completed.into_iter().rev() {
            if rename(to, from, false).is_err() { reversed = false; }
        }
        return Err(if reversed { err } else { rollback_error() });
    }
    Ok(moves.into_iter().map(|item| item.receipt).collect())
}

fn not_available(inbox_only: bool) -> IpcError {
    if inbox_only {
        IpcError::new("asset_not_in_inbox", "只能移动当前素材库未分类中的在线素材。")
    } else {
        IpcError::new("asset_not_in_root", "只能移动当前素材库内的在线素材。")
    }
}
