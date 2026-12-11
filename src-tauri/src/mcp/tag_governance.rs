// 职责：解析全局标签治理的模式和参数，收集受影响的绑定。
// 输入：合并、重命名或清理的参数及 SQLite 事务。
// 输出：已规范化的标签、唯一素材与源绑定快照。
use std::collections::BTreeMap;

use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::Value;

use super::{require_bound, storage::bindings, tags, Request, Tags};
use crate::models::IpcError;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Governance {
    Merge {
        source_tags: Vec<String>,
        target_tag: String,
        #[serde(default)]
        skip_offline: bool,
    },
    Rename {
        source_tag: String,
        target_tag: String,
        #[serde(default)]
        skip_offline: bool,
    },
    Cleanup {
        tags: Vec<String>,
        #[serde(default)]
        skip_offline: bool,
    },
}

pub(super) fn request(tx: &Transaction<'_>, args: Value) -> Result<Request, IpcError> {
    let mode = match args.get("mode").and_then(Value::as_str) {
        Some("merge") => "merge",
        Some("rename") => "rename",
        Some("cleanup") => "cleanup",
        _ => return Err(invalid("mode 必须是 merge、rename 或 cleanup。")),
    };
    let args: Governance = serde_json::from_value(args).map_err(|_| match mode {
        "merge" => invalid("merge 需要 source_tags 数组和 target_tag，不能混用其他模式的字段。"),
        "rename" => invalid("rename 需要 source_tag 和 target_tag，不能混用其他模式的字段。"),
        _ => invalid("cleanup 需要 tags 数组，不能混用其他模式的字段。"),
    })?;
    let (sources, target, skip_offline) = match args {
        Governance::Merge {
            source_tags,
            target_tag,
            skip_offline,
        } => (source_tags, Some(target_tag), skip_offline),
        Governance::Rename {
            source_tag,
            target_tag,
            skip_offline,
        } => (vec![source_tag], Some(target_tag), skip_offline),
        Governance::Cleanup { tags, skip_offline } => (tags, None, skip_offline),
    };
    if sources.is_empty() {
        return Err(invalid(if mode == "merge" {
            "source_tags 至少需要一个源标签。"
        } else {
            "tags 至少需要一个待清理的标签。"
        }));
    }
    require_bound(sources.len())?;
    if sources
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != sources.len()
    {
        return Err(invalid("源标签列表不能包含重复值。"));
    }
    let remove = tags(sources)?;
    let add = tags(target.into_iter().collect())?;
    if !add.is_disjoint(&remove) {
        return Err(invalid("目标标签不能与规范化后的源标签相同。"));
    }
    let mut watched = BTreeMap::new();
    let mut ids = Tags::new();
    for tag in &remove {
        let current = bindings(tx, tag)?;
        if current.is_empty() {
            return Err(IpcError::new(
                "mcp_tag_missing",
                format!("找不到源标签：{tag}"),
            ));
        }
        ids.extend(current.iter().cloned());
        require_bound(ids.len())?;
        watched.insert(tag.clone(), current);
    }
    let summary = match mode {
        "cleanup" => format!("清理 {} 个标签", remove.len()),
        "rename" => format!("重命名标签为 {}", add.first().unwrap()),
        _ => format!("合并 {} 个标签至 {}", remove.len(), add.first().unwrap()),
    };
    Ok(Request {
        mode,
        summary,
        ids,
        add,
        remove,
        watched,
        skip_offline,
    })
}

fn invalid(message: &str) -> IpcError {
    IpcError::new("invalid_args", message)
}
