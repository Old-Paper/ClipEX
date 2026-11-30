// 职责：校验并规划批量移动和素材信息更新。
// 输入：有界外部参数、只读事务、在线库及原件标识。
// 输出：无副作用预览与精确的 SQLite/文件前后态。
use super::{
    disk::{self, check_rel, open, parent, split},
    state::{self, conflict, FileChange, Item, Note, Stars},
};
use crate::mcp::{
    engine::invalid_args,
    undo::{Change, Plan},
};
use crate::{
    db::{notes::unix_ms, AppDb},
    folders::paths::{join, name, present, PinnedDir},
    identity::validate_uuid,
    media::ignore_rules::is_ignored_path,
    models::IpcError,
};
use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    asset_ids: Vec<String>,
    target_rel_dir: String,
    #[serde(default)]
    create_dir_if_missing: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    items: Vec<Update>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    asset_id: String,
    new_name: Option<String>,
    rating: Option<u8>,
    note: Option<String>,
    note_mode: Option<NoteMode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum NoteMode {
    Append,
    Replace,
}

pub(in crate::mcp) fn plan(
    _db: &AppDb,
    tx: &Transaction<'_>,
    data: &Path,
    name: &str,
    args: Value,
    online: &[String],
    device: &str,
) -> Result<Plan, IpcError> {
    let (edit, dest, create) = if name == "clipex_batch_move_assets" {
        let args: MoveArgs = serde_json::from_value(args).map_err(|_| invalid_args())?;
        check_rel(&args.target_rel_dir)?;
        let edits: Vec<_> = args
            .asset_ids
            .into_iter()
            .map(|asset_id| Update {
                asset_id,
                new_name: None,
                rating: None,
                note: None,
                note_mode: None,
            })
            .collect();
        (edits, Some(args.target_rel_dir), args.create_dir_if_missing)
    } else {
        let args: UpdateArgs = serde_json::from_value(args).map_err(|_| invalid_args())?;
        (args.items, None, false)
    };
    if !(1..=200).contains(&edit.len()) {
        return Err(IpcError::new("invalid_batch", "单批须为 1 至 200 项素材。"));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut roots = BTreeSet::new();
    let mut items = Vec::new();
    let mut created_dirs = Vec::new();
    let mut previews = Vec::new();
    for edit in edit {
        let id = edit.asset_id;
        validate_uuid(&id)?;
        if !ids.insert(id.clone())
            || edit.rating.is_some_and(|n| n > 5)
            || edit.note.is_none() && edit.note_mode.is_some()
        {
            return Err(invalid_args());
        }
        let (root, before) = state::read(tx, &id)?;
        roots.insert(root.clone());
        if dest.is_some() && roots.len() != 1 {
            return Err(invalid_args());
        }
        let pinned =
            PinnedDir::root(&state::root(tx, &root, online)?, data).map_err(|_| conflict(&id))?;
        check_rel(&before.rel)?;
        let (dir, leaf) = split(&before.rel);
        name_check(leaf, edit.new_name.as_deref())?;
        let src = parent(pinned.clone(), dir, false).map_err(|_| conflict(&id))?;
        let (_, file) = open(&src.path.join(leaf), false, &id)?;
        let target = parent(pinned, dest.as_deref().unwrap_or(dir), create)?;
        let new_leaf = edit.new_name.as_deref().unwrap_or(leaf);
        let mut after = before.clone();
        after.rel = join(&target.rel, new_leaf);
        if after.rel != before.rel && is_ignored_path(&target.path.join(new_leaf), false) {
            return Err(disk::invalid());
        }
        state::insert_location_key(&mut after, &target.path, new_leaf)?;
        let now = unix_ms();
        if let Some(value) = edit.rating.filter(|v| *v != before.stars.value) {
            after.stars = Stars {
                value,
                time: now.max(before.stars.time.saturating_add(1)),
                device: device.into(),
            };
        }
        if let Some(note) = edit.note {
            let old = before.note.as_ref();
            let old_body = old.map_or("", |n| &n.body);
            let body = if matches!(edit.note_mode, Some(NoteMode::Append))
                && !old_body.is_empty()
                && !note.is_empty()
            {
                format!("{old_body}\n{note}")
            } else if matches!(edit.note_mode, Some(NoteMode::Append)) && note.is_empty() {
                old_body.into()
            } else {
                note
            };
            if body.len() > 256 * 1024 {
                return Err(invalid_args());
            }
            if body != old_body {
                after.note = Some(Note {
                    body,
                    time: old.map_or(now, |n| now.max(n.time.saturating_add(1))),
                    device: device.into(),
                    extra: old.map_or_else(|| "{}".into(), |n| n.extra.clone()),
                });
            }
        }
        if after == before {
            continue;
        }
        if after.rel != before.rel {
            if !names.insert(after.key.clone()) || present(&target.path.join(new_leaf))? {
                return Err(conflict(&id));
            }
            state::target_free(tx, &after.key, &id)?;
            if !target.missing_dirs.is_empty() {
                if !created_dirs.is_empty() && created_dirs != target.missing_dirs {
                    return Err(conflict(&id));
                }
                created_dirs = target.missing_dirs;
            }
        }
        previews.push(json!({"asset_id":id,"from":before.rel,"to":after.rel,"rating_before":before.stars.value,
            "rating_after":after.stars.value,"note_changed":after.note != before.note,"creates_target_directory":target.missing}));
        items.push(Item {
            id,
            root,
            before,
            after,
            file,
        });
    }
    Ok(Plan {
        summary: if dest.is_some() {
            "同库批量移动素材"
        } else {
            "批量整理素材名称、星级与备注"
        }
        .into(),
        affected_count: items.len() as u32,
        preview: json!({"assets":previews}),
        change: Change::Files(FileChange {
            items,
            created_dirs,
        }),
    })
}

pub(super) fn name_check(old: &str, new: Option<&str>) -> Result<(), IpcError> {
    name(old)?;
    if let Some(new) = new {
        name(new)?;
        if Path::new(new).extension() != Path::new(old).extension() {
            return Err(disk::invalid());
        }
    }
    Ok(())
}
