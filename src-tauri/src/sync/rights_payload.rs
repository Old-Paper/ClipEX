// 职责：对 v1 版权扩展执行便携范围、条数与字节限制。
// 输入：一致读事务及选中根，或来自快照的隔离版权 JSON 和核心素材记录。
// 输出：有界版权 JSON 数组或可安全参与 LWW 写事务的版权记录。
use std::{collections::BTreeMap, fmt};

use rusqlite::Connection;
use serde::de::{Error, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use crate::{
    db::{rights, sync_meta::Kind},
    models::AssetRights,
};

use super::{json::StrictJson, Groups, MergeError};

const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 16 * 1024 * 1024;
// Allow worst-case JSON escaping of 256 KiB of text, plus bounded source fields.
const MAX_ENTRY_BYTES: usize = 2 * 1024 * 1024;

pub(super) fn encode(
    conn: &Connection,
    roots: &BTreeMap<String, String>,
    now_ms: i64,
) -> Result<Option<Vec<u8>>, MergeError> {
    if roots.is_empty() {
        return Ok(None);
    }
    let mut locations = conn.prepare(
        "SELECT l.root_id FROM locations l JOIN assets a USING(asset_id)
        WHERE l.asset_id=?1 AND l.missing=0 AND a.fingerprint!=?2",
    )?;
    let mut bytes = vec![b'['];
    let mut count = 0;
    rights::visit_records(conn, |row| -> Result<(), MergeError> {
        if !row.is_meaningful() {
            return Ok(());
        }
        let mut asset_locations = locations.query(rusqlite::params![
            row.asset_id,
            crate::db::enrichment::PENDING_FINGERPRINT,
        ])?;
        let mut selected = false;
        while let Some(location) = asset_locations.next()? {
            if roots.contains_key(&location.get::<_, String>(0)?) {
                selected = true;
                break;
            }
        }
        if !selected {
            return Ok(());
        }
        if !is_valid(&row, now_ms) {
            return Err(MergeError::Invalid("invalid local asset rights record"));
        }
        if count == MAX_ENTRIES {
            return Err(MergeError::RightsEntryLimit);
        }
        let encoded = serde_json::to_vec(&row)?;
        if encoded.len() > MAX_ENTRY_BYTES || bytes.len() + encoded.len() + 2 > MAX_BYTES {
            return Err(MergeError::RightsSizeLimit);
        }
        if count > 0 {
            bytes.push(b',');
        }
        bytes.extend(encoded);
        count += 1;
        Ok(())
    })?;
    bytes.push(b']');
    Ok((count > 0).then_some(bytes))
}

pub(super) fn decode(raw: &RawValue, groups: &Groups, now_ms: i64) -> Vec<AssetRights> {
    if raw.get().len() > MAX_BYTES {
        return Vec::new();
    }
    let Ok(RawRows(entries)) = serde_json::from_str(raw.get()) else {
        return Vec::new();
    };
    let mut winners = BTreeMap::<String, AssetRights>::new();
    for raw in entries {
        if raw.get().len() > MAX_ENTRY_BYTES {
            continue;
        }
        let Ok(StrictJson(value)) = serde_json::from_str(raw.get()) else {
            continue;
        };
        // An omitted status must not silently default to Unverified on the wire.
        if value.get("license_status").is_none() {
            continue;
        }
        let Ok(row) = serde_json::from_value::<AssetRights>(value) else {
            continue;
        };
        if !is_valid(&row, now_ms)
            || !groups
                .get(&row.asset_id)
                .is_some_and(|group| group.iter().any(|record| record.kind() == Kind::Asset))
        {
            continue;
        }
        use std::collections::btree_map::Entry;
        match winners.entry(row.asset_id.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(row);
            }
            Entry::Occupied(mut slot)
                if (row.updated_at, &row.device_id)
                    > (slot.get().updated_at, &slot.get().device_id) =>
            {
                slot.insert(row);
            }
            Entry::Occupied(_) => {}
        }
    }
    winners.into_values().collect()
}

fn is_valid(row: &AssetRights, now_ms: i64) -> bool {
    row.is_meaningful()
        && row.validate().is_ok()
        && super::snapshot::validate_clock(row.updated_at, now_ms).is_ok()
}

struct RawRows<'a>(Vec<&'a RawValue>);

impl<'de> Deserialize<'de> for RawRows<'de> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct RowsVisitor;
        impl<'de> Visitor<'de> for RowsVisitor {
            type Value = RawRows<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a bounded array of asset rights records")
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut input: S) -> Result<Self::Value, S::Error> {
                let mut rows = Vec::new();
                while let Some(row) = input.next_element::<&RawValue>()? {
                    if rows.len() == MAX_ENTRIES {
                        return Err(S::Error::custom("too many asset rights records"));
                    }
                    rows.push(row);
                }
                Ok(RawRows(rows))
            }
        }
        decoder.deserialize_seq(RowsVisitor)
    }
}
