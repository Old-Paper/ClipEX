// 职责：校验并逐项执行在线素材删除或缺失索引清理。
// 输入：已串行化的数据库写连接、挂载范围、素材 UUID 和预览选项。
// 输出：每项磁盘结果及独立提交的索引结果，保留部分失败的回执。
mod disk;
mod ident;
#[cfg(windows)]
mod recycle;

use std::{collections::HashSet, fs, path::Path};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::engine::invalid_args;
use crate::{db::MediaRoot, folders::paths::PinnedDir, identity::validate_uuid, models::IpcError};

use ident::Ident;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    asset_ids: Vec<String>,
    #[serde(default = "default_to_trash")]
    to_trash: bool,
    #[serde(default)]
    skip_offline: bool,
}

fn default_to_trash() -> bool {
    true
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum FileAction {
    None,
    Trashed,
    Deleted,
    AlreadyMissing,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    WouldTrash,
    WouldDelete,
    WouldClearMissing,
    Trashed,
    Deleted,
    ClearedMissing,
    SkippedOffline,
    Failed,
}

#[derive(Serialize)]
struct Item<'a> {
    asset_id: &'a str,
    status: Status,
    file_action: FileAction,
    index_removed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<IpcError>,
}

impl Item<'_> {
    fn apply(&mut self, action: FileAction) {
        self.file_action = action;
        self.status = match action {
            FileAction::Trashed => Status::Trashed,
            FileAction::Deleted => Status::Deleted,
            FileAction::AlreadyMissing => Status::ClearedMissing,
            FileAction::None => Status::Failed,
        };
    }
}

pub(super) fn delete(
    conn: &mut Connection,
    data: &Path,
    online: &[String],
    args: Value,
    dry_run: bool,
) -> Result<Value, IpcError> {
    let args: Args = serde_json::from_value(args).map_err(|_| invalid_args())?;
    if !(1..=200).contains(&args.asset_ids.len()) {
        return Err(invalid_args());
    }
    let mut ids = HashSet::new();
    for id in &args.asset_ids {
        validate_uuid(id)?;
        if !ids.insert(id) {
            return Err(invalid_args());
        }
    }

    let mut items = Vec::with_capacity(args.asset_ids.len());
    let mut skipped = Vec::new();
    for asset_id in &args.asset_ids {
        let mut item = Item {
            asset_id,
            status: Status::Failed,
            file_action: FileAction::None,
            index_removed: false,
            error: None,
        };
        if let Err(error) = delete_item(conn, data, online, args.to_trash, dry_run, &mut item) {
            if error.code == "root_offline" && args.skip_offline {
                item.status = Status::SkippedOffline;
                skipped.push(json!({"asset_id": asset_id, "reason": error.code}));
            } else {
                item.status = Status::Failed;
                item.error = Some(super::protocol::public_error(error));
            }
        }
        items.push(item);
    }

    let count = |status| items.iter().filter(|item| item.status == status).count();
    let file_count = |action| {
        items
            .iter()
            .filter(|item| item.file_action == action)
            .count()
    };
    let would_trash = count(Status::WouldTrash);
    let would_delete = count(Status::WouldDelete);
    let would_clear = count(Status::WouldClearMissing);
    let index_removed = items.iter().filter(|item| item.index_removed).count();
    Ok(json!({
        "dry_run": dry_run,
        "batch_id": null,
        "to_trash": args.to_trash,
        "affected_count": index_removed + would_trash + would_delete + would_clear,
        "index_removed_count": index_removed,
        "trashed_count": file_count(FileAction::Trashed),
        "deleted_count": file_count(FileAction::Deleted),
        "missing_count": count(Status::ClearedMissing),
        "would_trash_count": would_trash,
        "would_delete_count": would_delete,
        "would_clear_missing_count": would_clear,
        "skipped_count": skipped.len(),
        "failed_count": count(Status::Failed),
        "skipped_assets": skipped,
        "items": items,
    }))
}

fn delete_item(
    conn: &mut Connection,
    data: &Path,
    online: &[String],
    to_trash: bool,
    dry_run: bool,
    item: &mut Item<'_>,
) -> Result<(), IpcError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (root, rel, key, missing, ident): (MediaRoot, String, String, bool, Ident) = tx
        .query_row(
            "SELECT r.root_id,r.display_path,r.path_key,l.rel_path,l.path_key,l.missing,
                    a.size_bytes,l.file_mtime,a.fingerprint
             FROM locations l JOIN roots r USING(root_id) JOIN assets a USING(asset_id)
             WHERE l.asset_id=?1",
            [item.asset_id],
            |row| {
                Ok((
                    MediaRoot {
                        root_id: row.get(0)?,
                        display_path: row.get(1)?,
                        path_key: row.get(2)?,
                    },
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    Ident::new(row.get(6)?, row.get(7)?, row.get(8)?),
                ))
            },
        )
        .optional()?
        .ok_or_else(|| IpcError::new("asset_not_found", "没有找到该素材的挂载位置。"))?;
    if !online.contains(&root.root_id) {
        return Err(root_offline());
    }
    let pinned = PinnedDir::root(&root, data).map_err(|_| root_offline())?;
    fs::read_dir(&pinned.path).map_err(|_| root_offline())?;
    let target = disk::target(pinned, &rel, &key, !to_trash, Some(&ident))?;
    if missing && target.file.is_some() {
        return Err(IpcError::new(
            "mcp_delete_conflict",
            "索引标记缺失，但同路径已有文件。请先重新扫描，不会删除该文件。",
        ));
    }
    if dry_run {
        item.status = match (target.file.is_some(), to_trash) {
            (false, _) => Status::WouldClearMissing,
            (true, true) => Status::WouldTrash,
            (true, false) => Status::WouldDelete,
        };
        return Ok(());
    }

    // Check the cascade before changing the disk. The write is invisible until it commits.
    if tx.execute(
        "DELETE FROM assets WHERE asset_id=?1 AND EXISTS (
             SELECT 1 FROM locations WHERE asset_id=?1 AND root_id=?2 AND path_key=?3
         )",
        params![item.asset_id, root.root_id, key],
    )? != 1
    {
        return Err(IpcError::new("mcp_delete_conflict", "素材索引已变更。"));
    }

    let action = target.apply(to_trash)?;
    item.apply(action);
    tx.commit()?;
    item.index_removed = true;
    Ok(())
}

fn root_offline() -> IpcError {
    IpcError::new("root_offline", "素材所在的挂载库当前不可访问。")
}

fn replaced() -> IpcError {
    IpcError::new(
        "mcp_delete_replaced",
        "原件在导入后被替换（大小、mtime 或指纹不符）。请先重新扫描再删除，不会删除该文件。",
    )
}
