// 职责：规划在线素材的基础版权补全、覆盖与冲突安全撤销。
// 输入：素材 ID 或带候选值的条目、在线挂载及单写者事务。
// 输出：字段级变更与跳过原因；快照不读取或保存证书。
use std::collections::HashSet;

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    asset_scope::{excluded, unavailable},
    engine::invalid_args,
    undo::{Change, Plan},
};
use crate::{
    db::rights::fill::{self, conflict, Edit, Field},
    identity::validate_uuid,
    models::{AssetRights, IpcError, LicenseStatus},
};

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Ids(Ids),
    Items(Items),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ids {
    asset_ids: Vec<String>,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    skip_offline: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Items {
    items: Vec<Item>,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    skip_offline: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    asset_id: String,
    source_platform: Option<String>,
    author: Option<String>,
    source_url: Option<String>,
    rights_status: Option<LicenseStatus>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct RightsChange(pub(super) Vec<Snapshot>);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Snapshot {
    id: String,
    pub(super) root: String,
    existed: bool,
    edits: Vec<Edit>,
}

pub(super) fn asset_roots(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT root_id FROM locations WHERE asset_id=?1 AND missing=0",
        [id],
        |r| r.get(0),
    )
    .optional()
}

pub(super) fn plan(tx: &Transaction<'_>, args: Value, online: &[String]) -> Result<Plan, IpcError> {
    let (items, overwrite, skip_offline) =
        match serde_json::from_value(args).map_err(|_| invalid_args())? {
            Input::Ids(args) => (
                args.asset_ids
                    .into_iter()
                    .map(|asset_id| Item {
                        asset_id,
                        ..Item::default()
                    })
                    .collect(),
                args.overwrite,
                args.skip_offline,
            ),
            Input::Items(args) => (args.items, args.overwrite, args.skip_offline),
        };
    if !(1..=200).contains(&items.len()) {
        return Err(IpcError::new("invalid_batch", "单批须为 1 至 200 项素材。"));
    }
    let mut seen = HashSet::new();
    let mut snapshots = Vec::new();
    let mut skipped = Vec::new();
    let mut skipped_assets = Vec::new();
    let mut filled = Vec::new();
    for item in items {
        let id = item.asset_id;
        validate_uuid(&id)?;
        if !seen.insert(id.clone()) {
            return Err(invalid_args());
        }
        AssetRights {
            source_platform: item.source_platform.clone().unwrap_or_default(),
            author_name: item.author.clone().unwrap_or_default(),
            source_url: item.source_url.clone().unwrap_or_default(),
            ..AssetRights::default()
        }
        .validate_source_fields()?;
        if let Some(reason) = excluded(tx, &id, online)? {
            if skip_offline && matches!(reason, "asset_missing" | "root_offline") {
                skipped_assets.push(json!({"asset_id":id,"reason":reason}));
                continue;
            }
            return Err(unavailable(&id, reason));
        }
        let root = asset_roots(tx, &id)?.ok_or_else(conflict)?;
        let mut edits = Vec::new();
        let candidates = [
            (Field::SourcePlatform, item.source_platform),
            (Field::Author, item.author),
            (Field::SourceUrl, item.source_url),
            (
                Field::RightsStatus,
                item.rights_status.map(|status| status.as_str().to_owned()),
            ),
        ];
        let ids_only = candidates.iter().all(|(_, value)| value.is_none());
        for (field, candidate) in candidates {
            let Some(after) = candidate else {
                if ids_only {
                    skipped.push(json!({"asset_id":id,"field":field,"reason":"no_value_supplied"}));
                }
                continue;
            };
            let before = field.read(tx, &id)?;
            let was_empty = field.empty(before.as_deref());
            let reason = if !was_empty && (!overwrite || before.as_deref() == Some(after.as_str()))
            {
                "already_populated"
            } else if was_empty && field.empty(Some(&after)) {
                "no_value_supplied"
            } else {
                filled.push(json!({"asset_id":id,"field":field,"value":after}));
                edits.push(Edit {
                    field,
                    before,
                    after,
                });
                continue;
            };
            skipped.push(json!({"asset_id":id,"field":field,"reason":reason}));
        }
        if !edits.is_empty() {
            let existed = fill::clock(tx, &id)?.is_some();
            snapshots.push(Snapshot {
                id,
                root,
                existed,
                edits,
            });
        }
    }
    Ok(Plan {
        affected_count: snapshots.len() as u32,
        summary: if overwrite {
            "补全或覆盖基础版权字段"
        } else {
            "补全基础版权字段"
        }
        .to_owned(),
        preview: json!({"filled_fields":filled,"skipped_fields":skipped,"skipped_assets":skipped_assets}),
        change: Change::Rights(RightsChange(snapshots)),
    })
}

pub(super) fn is_at(
    tx: &Transaction<'_>,
    change: &RightsChange,
    after: bool,
    online: &[String],
) -> Result<bool, IpcError> {
    for item in &change.0 {
        if !online.contains(&item.root)
            || asset_roots(tx, &item.id)?.as_ref() != Some(&item.root)
            || !fill::matches(tx, &item.id, &item.edits, after, item.existed)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    change: &RightsChange,
    reverse: bool,
    online: &[String],
    device: &str,
) -> Result<(), IpcError> {
    if !is_at(tx, change, reverse, online)? {
        return Err(conflict());
    }
    for item in &change.0 {
        fill::apply(tx, &item.id, &item.edits, reverse, item.existed, device)?;
    }
    Ok(())
}
