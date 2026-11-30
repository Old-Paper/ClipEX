// 职责：规划在线库目录操作与重命名索引快照。
// 输入：受控目录请求、在线根及单写者事务。
// 输出：无副作用预览、可重放的目录和索引前后态。
#[path = "tools_folders_disk.rs"]
mod disk;
pub(super) use disk::{apply_change as apply, Applied};

use std::{fs, path::Path};

use rusqlite::{params, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    engine::invalid_args,
    undo::{Change, Plan},
};
use crate::{
    db::MediaRoot,
    folders::paths::{join, name, present, relative, PinnedDir},
    identity::validate_uuid,
    media::{ignore_rules::is_ignored_path, paths::path_key},
    models::IpcError,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Create {
        root_id: String,
        relative_path: String,
    },
    Rename {
        root_id: String,
        relative_path: String,
        new_name: String,
    },
    RemoveEmpty {
        root_id: String,
        relative_path: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct FolderChange {
    pub(super) root_id: String,
    op: Operation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Create(Vec<String>),
    Rename {
        from: String,
        to: String,
        rows: Vec<Indexed>,
    },
    RemoveEmpty(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Indexed {
    id: String,
    rel: String,
    missing: bool,
}

pub(super) fn move_dirs(root: &PinnedDir, dirs: &[String], reverse: bool) -> Result<(), IpcError> {
    disk::apply(root, &Operation::Create(dirs.to_vec()), reverse)
}

pub(super) fn move_dirs_at(
    root: &PinnedDir,
    dirs: &[String],
    after: bool,
) -> Result<bool, IpcError> {
    disk::matches(root, &Operation::Create(dirs.to_vec()), after)
}

fn valid(path: &str) -> Result<(), IpcError> {
    if path.is_empty() || path.len() > 4096 || path.split('/').count() > 64 {
        return Err(invalid_args());
    }
    relative(path)?;
    for part in path.split('/') {
        name(part)?;
    }
    Ok(())
}

fn root(
    tx: &Transaction<'_>,
    data: &Path,
    id: &str,
    online: &[String],
) -> Result<PinnedDir, IpcError> {
    validate_uuid(id)?;
    if !online.iter().any(|r| r == id) {
        return Err(conflict());
    }
    let mounted = tx.query_row(
        "SELECT display_path,path_key FROM roots WHERE root_id=?1",
        [id],
        |r| {
            Ok(MediaRoot {
                root_id: id.to_owned(),
                display_path: r.get(0)?,
                path_key: r.get(1)?,
            })
        },
    )?;
    PinnedDir::root(&mounted, data)
}

pub(super) fn plan(
    tx: &Transaction<'_>,
    data: &Path,
    args: Value,
    online: &[String],
) -> Result<Plan, IpcError> {
    let input: Input = serde_json::from_value(args).map_err(|_| invalid_args())?;
    let (root_id, rel) = match &input {
        Input::Create {
            root_id,
            relative_path,
        }
        | Input::Rename {
            root_id,
            relative_path,
            ..
        }
        | Input::RemoveEmpty {
            root_id,
            relative_path,
        } => (root_id, relative_path),
    };
    valid(rel)?;
    let pinned = root(tx, data, root_id, online)?;
    let (op, preview) = match input {
        Input::Create {
            ref relative_path, ..
        } => {
            let mut parent = pinned.clone();
            let mut current = String::new();
            let mut paths = Vec::new();
            for leaf in relative_path.split('/') {
                if is_ignored_path(&pinned.path.join(join(&current, leaf)), true) {
                    return Err(invalid_args());
                }
                if paths.is_empty() && present(&parent.path.join(leaf))? {
                    parent.child(leaf, false)?;
                    current = parent.rel.clone();
                } else {
                    current = join(&current, leaf);
                    paths.push(current.clone());
                }
            }
            let preview = json!({"op":"create","created_paths":paths});
            (Operation::Create(paths), preview)
        }
        Input::Rename {
            ref relative_path,
            ref new_name,
            ..
        } => {
            name(new_name)?;
            let mut source = pinned.clone();
            source.descend(relative_path)?;
            let from = source.rel.clone();
            let (parent, _) = disk::split(&from);
            let to = join(parent, new_name);
            if from == to || is_ignored_path(&pinned.path.join(&to), true) {
                return Err(invalid_args());
            }
            drop(source);
            disk::rename_ready(&pinned, &from, &to)?;
            let rows = indexed(tx, root_id, &pinned.path.join(&from))?;
            let preview = json!({"op":"rename","from":from,"to":to,"indexed_count":rows.len()});
            (Operation::Rename { from, to, rows }, preview)
        }
        Input::RemoveEmpty {
            ref relative_path, ..
        } => {
            let mut dir = pinned.clone();
            dir.descend(relative_path)?;
            if fs::read_dir(&dir.path)?.next().is_some() {
                return Err(IpcError::new(
                    "mcp_folder_not_empty",
                    "只允许移除不含任何子项的空目录。",
                ));
            }
            let preview = json!({"op":"remove_empty","relative_path":dir.rel});
            (Operation::RemoveEmpty(dir.rel), preview)
        }
    };
    let affected_count = match &op {
        Operation::Create(paths) => paths.len() as u32,
        _ => 1,
    };
    Ok(Plan {
        summary: "管理挂载目录".into(),
        affected_count,
        preview,
        change: Change::Folders(FolderChange {
            root_id: root_id.clone(),
            op,
        }),
    })
}

fn indexed(tx: &Transaction<'_>, root: &str, folder: &Path) -> Result<Vec<Indexed>, IpcError> {
    let key = path_key(folder)?;
    let mut stmt = tx.prepare_cached(
        "SELECT asset_id,rel_path,missing FROM locations WHERE root_id=?1
         AND path_key>=?2 AND path_key<?3 ORDER BY asset_id LIMIT 201",
    )?;
    let rows = stmt
        .query_map(params![root, format!("{key}/"), format!("{key}0")], |r| {
            Ok(Indexed {
                id: r.get(0)?,
                rel: r.get(1)?,
                missing: r.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() > 200 {
        return Err(IpcError::new(
            "invalid_batch",
            "单批最多重命名 200 条索引位置。",
        ));
    }
    Ok(rows)
}

fn expected(rows: &[Indexed], from: &str, to: &str) -> Result<Vec<Indexed>, IpcError> {
    let depth = from.split('/').count();
    rows.iter()
        .map(|row| {
            let rest = row.rel.split('/').skip(depth).collect::<Vec<_>>().join("/");
            if rest.is_empty() {
                return Err(conflict());
            }
            relative(&rest)?;
            Ok(Indexed {
                id: row.id.clone(),
                rel: join(to, &rest),
                missing: row.missing,
            })
        })
        .collect()
}

pub(super) fn is_at(
    tx: &Transaction<'_>,
    data: &Path,
    change: &FolderChange,
    after: bool,
    online: &[String],
) -> Result<bool, IpcError> {
    let root = root(tx, data, &change.root_id, online)?;
    disk::matches(&root, &change.op, after).and_then(|matches| {
        if !matches {
            return Ok(false);
        }
        let Operation::Rename { from, to, rows } = &change.op else {
            return Ok(true);
        };
        let (here, other, expected_rows) = if after {
            (to, from, expected(rows, from, to)?)
        } else {
            (from, to, rows.clone())
        };
        let here = root.path.join(here);
        let other = root.path.join(other);
        Ok(indexed(tx, &change.root_id, &here)? == expected_rows
            && (path_key(&here)? == path_key(&other)?
                || indexed(tx, &change.root_id, &other)?.is_empty()))
    })
}

fn conflict() -> IpcError {
    IpcError::new(
        "mcp_folder_conflict",
        "目录或相应的索引位置不符合快照，未执行本批操作。",
    )
}
