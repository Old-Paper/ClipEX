// 职责：校验在线索引只读 MCP 工具的参数及本机挂载范围。
// 输入：工具名、外部 JSON 参数、应用数据库及私有数据目录。
// 输出：在线挂载内的安全目录、标签及素材投影。
#[path = "read_detail.rs"]
mod detail;
#[path = "tools_dupes.rs"]
mod dupes;
#[path = "read_fields.rs"]
mod fields;
#[path = "read_note.rs"]
mod note;
pub(super) use detail::DETAIL_LIMIT;
pub(super) use fields::{DETAIL_FIELDS, SEARCH_FIELDS};
pub(super) use search::{CURSOR_LIMIT, SEARCH_LIMIT};
#[path = "read_lists.rs"]
mod lists;
#[path = "read_projection.rs"]
mod projection;
#[path = "read_search.rs"]
mod search;
#[path = "read_specs.rs"]
mod specs;

use std::{fs, path::Path};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

use crate::{
    db::{AppDb, MediaRoot},
    folders::paths::{name, PinnedDir},
    identity::validate_uuid,
    models::IpcError,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Serialize)]
struct Items<T> {
    items: Vec<T>,
}

pub(super) fn call(
    db: &AppDb,
    data_dir: &Path,
    tool: &str,
    args: Value,
) -> Result<Value, IpcError> {
    match tool {
        "clipex_list_libraries" => {
            let _: EmptyArgs = parse(args)?;
            encode(Items {
                items: lists::libraries(db, &online_roots(db, data_dir)?, data_dir)?,
            })
        }
        "clipex_list_folders" => encode(Items {
            items: lists::folders(db, data_dir, parse(args)?)?,
        }),
        "clipex_list_tags" => encode(Items {
            items: lists::tags(db, data_dir, parse(args)?)?,
        }),
        "clipex_find_duplicates" => dupes::find(db, data_dir, parse(args)?),
        "clipex_search_assets" => encode(search::search(db, data_dir, parse(args)?)?),
        "clipex_get_assets_detail" => encode(detail::get(db, data_dir, parse(args)?)?),
        _ => Err(invalid_args()),
    }
}

pub(super) fn online_roots(db: &AppDb, data_dir: &Path) -> Result<Vec<MediaRoot>, IpcError> {
    Ok(db
        .mounted_roots()?
        .into_iter()
        .filter(|root| validate_uuid(&root.root_id).is_ok() && open_root(root, data_dir).is_some())
        .collect())
}

fn open_root(root: &MediaRoot, data_dir: &Path) -> Option<PinnedDir> {
    let dir = PinnedDir::root(root, data_dir).ok()?;
    fs::read_dir(&dir.path).ok()?;
    Some(dir)
}

fn scoped_roots(db: &AppDb, data_dir: &Path, id: Option<&str>) -> Result<Vec<MediaRoot>, IpcError> {
    if let Some(id) = id {
        return Ok(db
            .get_root(id)
            .map_err(|err| {
                if err.code == "invalid_id" {
                    invalid_args()
                } else {
                    err
                }
            })?
            .filter(|root| open_root(root, data_dir).is_some())
            .into_iter()
            .collect());
    }
    online_roots(db, data_dir)
}

fn validate_relative(path: &str) -> Result<(), IpcError> {
    if path.chars().count() > 1024 || path.split('/').count() > 128 {
        return Err(invalid_args());
    }
    if !path.is_empty() {
        for part in path.split('/') {
            name(part).map_err(|_| invalid_args())?;
        }
    }
    Ok(())
}

fn invalid_args() -> IpcError {
    IpcError::new("invalid_arguments", "MCP 工具参数无效。")
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, IpcError> {
    serde_json::from_value(args).map_err(|_| invalid_args())
}

fn encode<T: Serialize>(value: T) -> Result<Value, IpcError> {
    serde_json::to_value(value).map_err(|_| IpcError::new("mcp_read_error", "无法读取素材索引。"))
}
