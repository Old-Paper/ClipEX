// 职责：查询在线挂载库、普通子目录及其标签频率。
// 输入：已核验挂载、可选目录/库过滤和排序参数。
// 输出：仅包含名称、相对目录、标识和计数的列表。
use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use super::{invalid_args, open_root, scoped_roots, validate_relative};
use crate::{
    db::{AppDb, MediaRoot},
    folders::{inbox::UNCATEGORIZED_DIR, paths::name},
    models::IpcError,
};

const MAX_ITEMS: usize = 1000;

#[derive(Serialize)]
pub(super) struct Library {
    root_id: String,
    name: String,
    online: bool,
    total_count: u64,
    uncategorized_count: u64,
}

pub(super) fn libraries(
    db: &AppDb,
    roots: &[MediaRoot],
    data: &Path,
) -> Result<Vec<Library>, IpcError> {
    let mut results = Vec::new();
    for root in roots.iter().take(MAX_ITEMS) {
        let Some(mut dir) = open_root(root, data) else {
            continue;
        };
        let display = dir.path.file_name().and_then(|v| v.to_str());
        let label = display
            .filter(|v| name(v).is_ok())
            .unwrap_or("素材库")
            .to_owned();
        let inbox = dir.descend(UNCATEGORIZED_DIR).is_ok();
        let prefix = format!(
            "{}/{}",
            root.path_key.trim_end_matches('/'),
            UNCATEGORIZED_DIR
        );
        let (total_count, uncategorized_count) = db.read(|conn| {
            Ok(conn.query_row(
                "SELECT count(*), count(CASE WHEN ?2 AND path_key>=?3 AND path_key<?4
                  AND instr(substr(path_key,length(?3)+1),'/')=0 THEN 1 END)
                 FROM locations WHERE root_id=?1 AND missing=0",
                rusqlite::params![
                    root.root_id,
                    inbox,
                    format!("{prefix}/"),
                    format!("{prefix}0")
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })?;
        results.push(Library {
            root_id: root.root_id.clone(),
            name: label,
            online: true,
            total_count,
            uncategorized_count,
        });
    }
    Ok(results)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FolderArgs {
    root_id: String,
    folder_rel: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Folder {
    root_id: String,
    rel_dir: String,
    parent_rel_dir: Option<String>,
    name: String,
    direct_count: u64,
    total_count: u64,
}

pub(super) fn folders(db: &AppDb, data: &Path, args: FolderArgs) -> Result<Vec<Folder>, IpcError> {
    if let Some(parent) = &args.folder_rel {
        validate_relative(parent)?;
    }
    let roots = scoped_roots(db, data, Some(&args.root_id))?;
    let Some(root) = roots.first() else {
        return Ok(vec![]);
    };
    let Some(mut dir) = open_root(root, data) else {
        return Ok(vec![]);
    };
    if let Some(parent) = &args.folder_rel {
        if dir.descend(parent).is_err() {
            return Ok(vec![]);
        }
    }
    let mut result = Vec::new();
    let mut pending = vec![args.folder_rel.unwrap_or_default()];
    while let Some(parent) = pending.pop() {
        let mut dir = dir.clone();
        // Reopen from the root for canonical casing and to pin the full chain.
        if !parent.is_empty() {
            let Some(mut reopened) = open_root(root, data) else {
                break;
            };
            if reopened.descend(&parent).is_err() {
                continue;
            }
            dir = reopened;
        }
        let Ok(entries) = fs::read_dir(&dir.path) else {
            continue;
        };
        let mut names = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|leaf| name(leaf).is_ok())
            .filter(|leaf| dir.clone().child(leaf, false).is_ok())
            .collect::<Vec<_>>();
        names.sort_unstable();
        for leaf in names {
            let rel_dir = crate::folders::paths::join(&parent, &leaf);
            if validate_relative(&rel_dir).is_err() {
                continue;
            }
            let key = if cfg!(windows) {
                rel_dir.to_lowercase()
            } else {
                rel_dir.clone()
            };
            let prefix = format!("{}/{key}", root.path_key.trim_end_matches('/'));
            let (direct_count, total_count) = db.read(|conn| {
                Ok(conn.query_row(
                    "SELECT count(CASE WHEN instr(substr(path_key,length(?2)+1),'/')=0 THEN 1 END), count(*)
                     FROM locations WHERE root_id=?1 AND missing=0 AND path_key>=?2 AND path_key<?3",
                    rusqlite::params![root.root_id, format!("{prefix}/"), format!("{prefix}0")],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })?;
            pending.push(rel_dir.clone());
            result.push(Folder {
                root_id: root.root_id.clone(),
                rel_dir,
                parent_rel_dir: (!parent.is_empty()).then(|| parent.clone()),
                name: leaf,
                direct_count,
                total_count,
            });
            if result.len() == MAX_ITEMS {
                return Ok(result);
            }
        }
    }
    result.sort_unstable_by(|a, b| a.rel_dir.cmp(&b.rel_dir));
    Ok(result)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sort {
    #[default]
    Frequency,
    Name,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TagArgs {
    root_id: Option<String>,
    #[serde(default)]
    sort: Sort,
}

#[derive(Serialize)]
pub(super) struct Tag {
    tag: String,
    asset_count: u64,
}

pub(super) fn tags(db: &AppDb, data: &Path, args: TagArgs) -> Result<Vec<Tag>, IpcError> {
    let roots = scoped_roots(db, data, args.root_id.as_deref())?;
    let root_ids = roots.iter().map(|root| &root.root_id).collect::<Vec<_>>();
    let ids = serde_json::to_string(&root_ids).map_err(|_| invalid_args())?;
    let order = match args.sort {
        Sort::Frequency => "2 DESC, 1",
        Sort::Name => "1",
    };
    let sql = format!(
        "SELECT t.tag, count(*) FROM asset_tags t
        JOIN locations l ON l.asset_id=t.asset_id AND l.missing=0
        WHERE l.root_id IN (SELECT value FROM json_each(?1)) AND length(t.tag)<=256
        GROUP BY t.tag ORDER BY {order} LIMIT {MAX_ITEMS}"
    );
    Ok(db.read(|conn| {
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([ids], |r| {
            Ok(Tag {
                tag: r.get(0)?,
                asset_count: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?)
}
