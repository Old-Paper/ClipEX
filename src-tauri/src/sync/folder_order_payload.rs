// 职责：把文件夹排序限制为便携、有限且确定性的快照载荷。
// 输入：经提交标记校验的排序扩展或本地排序组。
// 输出：经过防御性解析的分组及稳定的远端胜者。
use std::{cmp::Ordering, collections::BTreeMap};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{folders::paths, identity::validate_uuid};

use super::rclone::mirror_roots::validate_name;

pub(crate) const MAX_GROUPS: usize = 4096;
pub(crate) const MAX_ENTRIES: usize = 65_536;
pub(crate) const MAX_PER_GROUP: usize = 4096;
const MAX_PARENT_BYTES: usize = 4096;
const MAX_CLOCK_SKEW_MS: i64 = 300_000;
pub(crate) const MAX_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct SyncedFolderOrderGroup {
    pub mirror_dir_name: String,
    pub parent_rel_path: String,
    pub entries: Vec<SyncedFolderOrderEntry>,
    pub updated_at: i64,
    pub device_id: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct SyncedFolderOrderEntry {
    pub name: String,
    pub seq: f64,
}

impl Default for SyncedFolderOrderEntry {
    fn default() -> Self {
        Self {
            name: String::new(),
            seq: f64::NAN,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireGroup<'a> {
    mirror_dir_name: String,
    parent_rel_path: Option<String>,
    #[serde(borrow)]
    entries: Option<&'a RawValue>,
    updated_at: Option<i64>,
    device_id: String,
}

pub(crate) fn valid_parent(parent: &str) -> bool {
    parent.len() <= MAX_PARENT_BYTES
        && (parent.is_empty() || parent.split('/').all(valid_entry_name))
}

pub(crate) fn valid_entry_name(name: &str) -> bool {
    paths::name(name).is_ok()
}

pub(crate) fn decode(raw: &RawValue, now: i64) -> Vec<SyncedFolderOrderGroup> {
    if raw.get().len() > MAX_PAYLOAD_BYTES {
        return Vec::new();
    }
    let Ok(groups) = serde_json::from_str::<Vec<&RawValue>>(raw.get()) else {
        return Vec::new();
    };
    let mut left = MAX_ENTRIES;
    groups
        .into_iter()
        .take(MAX_GROUPS)
        .filter_map(|raw| {
            let wire: WireGroup<'_> = serde_json::from_str(raw.get()).ok()?;
            let parent_rel_path = wire.parent_rel_path?;
            let updated_at = wire.updated_at?;
            if validate_name(&wire.mirror_dir_name).is_err()
                || !valid_parent(&parent_rel_path)
                || !(0..=now.saturating_add(MAX_CLOCK_SKEW_MS)).contains(&updated_at)
                || validate_uuid(&wire.device_id).is_err()
            {
                return None;
            }
            let items: Vec<&RawValue> = serde_json::from_str(wire.entries?.get()).ok()?;
            if items.len() > left || items.len() > MAX_PER_GROUP {
                return None;
            }
            left -= items.len();
            let explicitly_empty = items.is_empty();
            let mut entries = BTreeMap::<_, SyncedFolderOrderEntry>::new();
            for raw in items {
                let Ok(entry) = serde_json::from_str::<SyncedFolderOrderEntry>(raw.get()) else {
                    continue;
                };
                if valid_entry_name(&entry.name) && entry.seq.is_finite() {
                    let key = entry.name.to_lowercase();
                    let slot = entries.entry(key).or_insert_with(|| entry.clone());
                    if entry_cmp(&entry, slot).is_gt() {
                        *slot = entry;
                    }
                }
            }
            // An explicit empty group clears an old order. Garbage must never act as a clear.
            if entries.is_empty() && !explicitly_empty {
                return None;
            }
            Some(SyncedFolderOrderGroup {
                mirror_dir_name: wire.mirror_dir_name,
                parent_rel_path,
                entries: entries.into_values().collect(),
                updated_at,
                device_id: wire.device_id,
            })
        })
        .collect()
}

pub(crate) type OrderWinners = BTreeMap<String, BTreeMap<String, SyncedFolderOrderGroup>>;

pub(crate) fn merge_group(groups: &mut OrderWinners, group: SyncedFolderOrderGroup) {
    let parents = groups
        .entry(group.mirror_dir_name.to_lowercase())
        .or_default();
    let slot = parents.entry(group.parent_rel_path.to_lowercase());
    use std::collections::btree_map::Entry;
    match slot {
        Entry::Vacant(slot) => {
            slot.insert(group);
        }
        Entry::Occupied(mut slot) if winner_cmp(&group, slot.get()).is_gt() => {
            slot.insert(group);
        }
        Entry::Occupied(_) => {}
    }
}

fn entry_cmp(a: &SyncedFolderOrderEntry, b: &SyncedFolderOrderEntry) -> Ordering {
    a.name.cmp(&b.name).then_with(|| a.seq.total_cmp(&b.seq))
}

fn winner_cmp(a: &SyncedFolderOrderGroup, b: &SyncedFolderOrderGroup) -> Ordering {
    // A normal writer never emits different values for the same version. Resolve such
    // malformed ties between remote snapshots reproducibly, not by listing order.
    (a.updated_at, &a.device_id)
        .cmp(&(b.updated_at, &b.device_id))
        .then_with(|| {
            a.entries
                .iter()
                .map(|e| (&e.name, e.seq.to_bits()))
                .cmp(b.entries.iter().map(|e| (&e.name, e.seq.to_bits())))
        })
        .then_with(|| a.mirror_dir_name.cmp(&b.mirror_dir_name))
        .then_with(|| a.parent_rel_path.cmp(&b.parent_rel_path))
}
