// 职责：读取和恢复单个素材的标签关系及同步时钟。
// 输入：SQLite 事务、在线挂载集合、素材与前后态。
// 输出：有界标签快照，仅写 asset_tags 与 label_sets。
use std::collections::BTreeSet;

use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::models::IpcError;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Clock {
    updated_at: i64,
    device: String,
    extra: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct State {
    pub tags: BTreeSet<String>,
    clock: Option<Clock>,
}

impl State {
    pub(super) fn with_tags(
        &self,
        tx: &Transaction<'_>,
        id: &str,
        tags: BTreeSet<String>,
        device: &str,
        now: i64,
    ) -> Result<Self, IpcError> {
        // The anchor also owns the palette; never cascade-delete colors on tag cleanup.
        if tags.is_empty()
            && !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM asset_colors WHERE asset_id=?1)",
                [id],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Ok(Self { tags, clock: None });
        }
        let updated_at = self
            .clock
            .as_ref()
            .map_or(now, |c| now.max(c.updated_at.saturating_add(1)));
        Ok(Self {
            tags,
            clock: Some(Clock {
                updated_at,
                device: device.to_owned(),
                extra: self
                    .clock
                    .as_ref()
                    .map_or_else(|| "{}".to_owned(), |c| c.extra.clone()),
            }),
        })
    }
}

pub(super) fn bindings(tx: &Transaction<'_>, tag: &str) -> Result<BTreeSet<String>, IpcError> {
    let mut stmt = tx.prepare_cached("SELECT asset_id FROM asset_tags WHERE tag=?1 LIMIT 201")?;
    let rows = stmt.query_map([tag], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn read(tx: &Transaction<'_>, id: &str, online: &[String]) -> Result<State, IpcError> {
    let mut locations =
        tx.prepare_cached("SELECT root_id FROM locations WHERE asset_id=?1 AND missing=0")?;
    let roots: Vec<String> = locations
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !roots.iter().any(|root| online.contains(root)) {
        return Err(IpcError::new(
            "mcp_offline_asset",
            format!("素材不在在线范围内：{id}"),
        ));
    }
    let mut query = tx.prepare_cached("SELECT tag FROM asset_tags WHERE asset_id=?1 LIMIT 2001")?;
    let tags: BTreeSet<String> = query
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let clock = tx
        .query_row(
            "SELECT updated_at, device_id, extra_json FROM label_sets WHERE asset_id=?1",
            [id],
            |row| {
                Ok(Clock {
                    updated_at: row.get(0)?,
                    device: row.get(1)?,
                    extra: row.get(2)?,
                })
            },
        )
        .optional()?;
    if tags.len() > 2000
        || tags.iter().any(|tag| tag.len() > 4096)
        || clock.as_ref().is_some_and(|c| c.extra.len() > 65536)
    {
        return Err(IpcError::new(
            "mcp_snapshot_limit",
            "素材标签快照超出容量；未执行整理。",
        ));
    }
    Ok(State { tags, clock })
}

pub(super) fn write(
    tx: &Transaction<'_>,
    id: &str,
    before: &State,
    after: &State,
) -> Result<(), IpcError> {
    if let Some(clock) = &after.clock {
        tx.execute("INSERT INTO label_sets(asset_id,updated_at,device_id,extra_json) VALUES(?1,?2,?3,?4)
            ON CONFLICT(asset_id) DO UPDATE SET updated_at=excluded.updated_at,device_id=excluded.device_id,
            extra_json=excluded.extra_json", params![id, clock.updated_at, clock.device, clock.extra])?;
    }
    for tag in before.tags.difference(&after.tags) {
        tx.execute(
            "DELETE FROM asset_tags WHERE asset_id=?1 AND tag=?2",
            params![id, tag],
        )?;
    }
    for tag in after.tags.difference(&before.tags) {
        tx.execute(
            "INSERT INTO asset_tags(asset_id,tag) VALUES(?1,?2)",
            params![id, tag],
        )?;
    }
    if after.clock.is_none() {
        // A later palette write owns its anchor even when undo restores a bare state.
        tx.execute(
            "DELETE FROM label_sets WHERE asset_id=?1
             AND NOT EXISTS(SELECT 1 FROM asset_colors WHERE asset_id=?1)",
            [id],
        )?;
    }
    Ok(())
}
