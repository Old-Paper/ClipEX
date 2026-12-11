// 职责：预校验 v1 元数据快照及素材依赖分组。
// 输入：库身份、预期远端对象身份、v1 元数据载荷和本机时间。
// 输出：可在单一写事务提交的已验证记录及文件夹排序扩展。
mod export;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    models::AssetRights,
    sync::folder_order_payload::{self, SyncedFolderOrderGroup},
};

pub use export::export_metadata_snapshot;
pub(in crate::sync) use export::export_with_extensions;

use super::{
    json::SnapshotJson,
    portable::{self, MAX_SAFE_INT},
    record::{Record, WireRecord},
    rights, valid_id, Groups, MergeError,
};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 250_000;
const MAX_CLOCK_SKEW_MS: i64 = 300_000;

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Header {
    schema_version: u64,
    library_id: String,
    device_id: String,
    snapshot_id: String,
    exported_at: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Envelope {
    schema_version: u64,
    library_id: String,
    device_id: String,
    snapshot_id: String,
    exported_at: Option<i64>,
    records: Option<Vec<WireRecord>>,
    #[serde(flatten)]
    extensions: Map<String, Value>,
}

impl Header {
    fn validate(&self, expected: &str, now_ms: i64) -> Result<(), MergeError> {
        if self.schema_version != 1 {
            return Err(MergeError::UnsupportedVersion(self.schema_version));
        }
        valid_id(expected)?;
        valid_id(&self.library_id)?;
        valid_id(&self.device_id)?;
        valid_id(&self.snapshot_id)?;
        if self.library_id != expected {
            return Err(MergeError::WrongLibrary);
        }
        if let Some(exported_at) = self.exported_at {
            validate_clock(exported_at, now_ms)?;
        }
        Ok(())
    }
}

pub(super) struct ValidatedSnapshot {
    pub groups: Groups,
    pub orders: Vec<SyncedFolderOrderGroup>,
    pub rights: Vec<AssetRights>,
}

pub(super) fn validate(
    library: &str,
    expected_object_ids: Option<(&str, &str)>,
    json: &[u8],
    now_ms: i64,
) -> Result<ValidatedSnapshot, MergeError> {
    if json.len() > MAX_BYTES {
        return Err(MergeError::SizeLimit);
    }
    if !(0..=MAX_SAFE_INT).contains(&now_ms) {
        return Err(MergeError::Invalid("invalid local clock"));
    }
    let SnapshotJson {
        core: value,
        orders,
        rights,
    } = serde_json::from_slice(json)?;
    let Value::Object(container) = &value else {
        return Err(MergeError::Invalid("snapshot must be an object"));
    };
    if let Some(version) = container.get("schema_version").and_then(Value::as_u64) {
        if version != 1 {
            return Err(MergeError::UnsupportedVersion(version));
        }
    }
    if !container
        .get("records")
        .and_then(Value::as_array)
        .is_some_and(|records| records.iter().all(Value::is_object))
    {
        return Err(MergeError::Invalid("records must be an array of objects"));
    }
    let envelope: Envelope = serde_json::from_value(value)?;
    let header = Header {
        schema_version: envelope.schema_version,
        library_id: envelope.library_id,
        device_id: envelope.device_id,
        snapshot_id: envelope.snapshot_id,
        exported_at: envelope.exported_at,
    };
    header.validate(library, now_ms)?;
    if let Some((device, snapshot)) = expected_object_ids {
        if header.device_id != device || header.snapshot_id != snapshot {
            return Err(MergeError::Invalid(
                "cloud object and snapshot identity differ",
            ));
        }
    }
    portable::validate(&envelope.extensions)?;
    let records = envelope
        .records
        .ok_or(MergeError::Invalid("missing records"))?;
    if records.len() > MAX_RECORDS {
        return Err(MergeError::RecordLimit);
    }
    let mut groups: Groups = BTreeMap::new();
    for wire in records {
        let mut record = Record::decode(wire)?;
        validate_clock(record.row.updated_at, now_ms)?;
        record.badge = record
            .badge
            .filter(|badge| validate_clock(badge.updated_at, now_ms).is_ok());
        let group = groups.entry(record.row.asset_id.clone()).or_default();
        if group.iter().any(|other| other.kind() == record.kind()) {
            return Err(MergeError::Invalid("duplicate snapshot record"));
        }
        group.push(record);
    }
    for group in groups.values_mut() {
        group.sort_unstable_by_key(Record::kind);
    }
    let rights = rights.map_or_else(Vec::new, |raw| rights::decode(raw, &groups, now_ms));
    Ok(ValidatedSnapshot {
        groups,
        orders: orders.map_or_else(Vec::new, |raw| folder_order_payload::decode(raw, now_ms)),
        rights,
    })
}

pub(super) fn validate_clock(clock: i64, now_ms: i64) -> Result<(), MergeError> {
    if !(0..=MAX_SAFE_INT).contains(&clock) {
        return Err(MergeError::Invalid("invalid timestamp"));
    }
    if clock > now_ms + MAX_CLOCK_SKEW_MS {
        return Err(MergeError::FutureClock);
    }
    Ok(())
}
