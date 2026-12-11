// 职责：规划全局标签治理、逐素材打标及精确撤销。
// 输入：在线库范围、规范化标签、绑定前后态与 SQLite 事务。
// 输出：无副作用预览、受限标签变更与可验证快照。
#[path = "tag_governance.rs"]
mod governance;
#[path = "tag_state.rs"]
mod storage;

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    asset_scope::{excluded, unavailable},
    engine::invalid_args,
    undo::{Change, Plan},
};
use crate::{
    db::{notes::unix_ms, tags::normalize_tag, AppDb},
    identity::validate_uuid,
    models::IpcError,
};
use storage::{bindings, read, write, State};

type Tags = BTreeSet<String>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct TagChange {
    pub(super) assets: Vec<Item>,
    before_bindings: BTreeMap<String, Tags>,
    after_bindings: BTreeMap<String, Tags>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Item {
    pub(super) id: String,
    before: State,
    after: State,
}

struct Request {
    mode: &'static str,
    summary: String,
    ids: Tags,
    add: Tags,
    remove: Tags,
    watched: BTreeMap<String, Tags>,
    skip_offline: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    asset_ids: Vec<String>,
    #[serde(default)]
    add_tags: Vec<String>,
    #[serde(default)]
    remove_tags: Vec<String>,
    #[serde(default)]
    skip_offline: bool,
}

impl Batch {
    fn request(args: Value) -> Result<Request, IpcError> {
        let batch: Self = serde_json::from_value(args).map_err(|_| invalid_args())?;
        require_bound(batch.asset_ids.len())?;
        require_bound(batch.add_tags.len() + batch.remove_tags.len())?;
        let mut ids = Tags::new();
        for id in batch.asset_ids {
            validate_uuid(&id)?;
            if !ids.insert(id) {
                return Err(invalid_args());
            }
        }
        let add = tags(batch.add_tags)?;
        let remove = tags(batch.remove_tags)?;
        if !add.is_disjoint(&remove) {
            return Err(invalid_args());
        }
        Ok(Request {
            mode: "batch",
            summary: "批量调整素材标签".to_owned(),
            ids,
            add,
            remove,
            watched: BTreeMap::new(),
            skip_offline: batch.skip_offline,
        })
    }
}

pub(super) fn plan(
    _db: &AppDb,
    tx: &Transaction<'_>,
    name: &str,
    args: Value,
    online: &[String],
    device: &str,
) -> Result<Plan, IpcError> {
    let request = if name == "clipex_batch_tag_assets" {
        Batch::request(args)?
    } else {
        governance::request(tx, args)?
    };
    let Request {
        mode,
        summary,
        ids,
        add,
        remove,
        watched,
        skip_offline,
    } = request;
    let mut assets = Vec::new();
    let mut changes = Vec::new();
    let mut skipped_ids = Tags::new();
    let mut skipped_assets = Vec::new();
    let now = unix_ms();
    for id in ids {
        if let Some(reason) = excluded(tx, &id, online)? {
            if skip_offline && matches!(reason, "asset_missing" | "root_offline") {
                skipped_assets.push(json!({"asset_id":id,"reason":reason}));
                skipped_ids.insert(id);
                continue;
            }
            return Err(unavailable(&id, reason));
        }
        let before = read(tx, &id)?;
        let mut next = before.tags.clone();
        next.retain(|tag| !remove.contains(tag));
        next.extend(add.iter().cloned());
        if next == before.tags {
            continue;
        }
        changes.push(
            json!({"asset_id":id,"add_tags":next.difference(&before.tags).collect::<Vec<_>>(),
            "remove_tags":before.tags.difference(&next).collect::<Vec<_>>()}),
        );
        let after = before.with_tags(tx, &id, next, device, now)?;
        assets.push(Item { id, before, after });
    }
    let after_bindings = watched
        .iter()
        .map(|(tag, ids)| {
            (
                tag.clone(),
                ids.intersection(&skipped_ids).cloned().collect(),
            )
        })
        .collect();
    Ok(Plan {
        summary,
        affected_count: assets.len() as u32,
        preview: json!({"mode":mode,"assets":changes,"skipped_assets":skipped_assets}),
        change: Change::Tags(TagChange {
            assets,
            before_bindings: watched,
            after_bindings,
        }),
    })
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    change: &TagChange,
    reverse: bool,
    online: &[String],
) -> Result<(), IpcError> {
    if conflict(tx, change, reverse, online)?.is_some() {
        return Err(IpcError::new(
            "mcp_snapshot_conflict",
            "标签绑定已变化，未改动批次。",
        ));
    }
    for item in &change.assets {
        let (from, to) = if reverse {
            (&item.after, &item.before)
        } else {
            (&item.before, &item.after)
        };
        write(tx, &item.id, from, to)?;
    }
    Ok(())
}

pub(super) fn is_at(
    tx: &Transaction<'_>,
    change: &TagChange,
    after: bool,
    online: &[String],
) -> Result<bool, IpcError> {
    Ok(conflict(tx, change, after, online)?.is_none())
}

fn conflict(
    tx: &Transaction<'_>,
    change: &TagChange,
    after: bool,
    online: &[String],
) -> Result<Option<String>, IpcError> {
    let expected = if after {
        &change.after_bindings
    } else {
        &change.before_bindings
    };
    for (tag, ids) in expected {
        if bindings(tx, tag)? != *ids {
            return Ok(Some(tag.clone()));
        }
    }
    for item in &change.assets {
        let expect = if after { &item.after } else { &item.before };
        if excluded(tx, &item.id, online)?.is_some() || read(tx, &item.id)? != *expect {
            return Ok(Some(item.id.clone()));
        }
    }
    Ok(None)
}

fn tags(input: Vec<String>) -> Result<Tags, IpcError> {
    input
        .into_iter()
        .map(|tag| {
            if tag.len() > 512 {
                return Err(invalid_args());
            }
            normalize_tag(&tag)?.ok_or_else(invalid_args)
        })
        .collect()
}

fn require_bound(len: usize) -> Result<(), IpcError> {
    if (1..=200).contains(&len) {
        return Ok(());
    }
    Err(IpcError::new(
        "invalid_batch",
        "单批须为 1 至 200 条素材或标签。",
    ))
}
