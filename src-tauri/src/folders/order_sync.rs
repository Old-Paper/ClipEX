// 职责：映射镜像排序、执行本地组 LWW、认领换机排序。
// 输入：已选择的镜像根、已提交排序或用户挂载目录。
// 输出：便携快照条目，或原子变更的本地排序文件。
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{
    db::{AppDb, MediaRoot},
    models::{IpcError, RootInfo},
    state::AppState,
    sync::folder_order_payload::{
        merge_group, valid_entry_name, valid_parent, OrderWinners, SyncedFolderOrderEntry,
        SyncedFolderOrderGroup, MAX_ENTRIES, MAX_GROUPS, MAX_PAYLOAD_BYTES, MAX_PER_GROUP,
    },
};

use super::{order::FolderOrder, order_versions::OrderVersion, paths::key};

pub(crate) fn export(
    data: &Path,
    mirrors: &BTreeMap<String, String>,
    device: &str,
) -> Result<Vec<SyncedFolderOrderGroup>, IpcError> {
    if mirrors.is_empty() {
        return Ok(Vec::new());
    }
    let order = FolderOrder::load(data)?;
    let mut result = Vec::new();
    let mut entries_left = MAX_ENTRIES;
    for (root, mirror) in mirrors {
        let Some(groups) = order.roots.get(root) else {
            continue;
        };
        for (parent, positions) in groups {
            if !valid_parent(parent) {
                continue;
            }
            let version = order.group_versions.get(root).and_then(|p| p.get(parent));
            let entries: Vec<_> = positions
                .iter()
                .filter(|(name, seq)| valid_entry_name(name) && seq.is_finite())
                .map(|(name, seq)| SyncedFolderOrderEntry {
                    name: name.clone(),
                    seq: *seq,
                })
                .collect();
            if entries.is_empty() && (!positions.is_empty() || version.is_none()) {
                continue;
            }
            if result.len() == MAX_GROUPS
                || entries.len() > entries_left
                || entries.len() > MAX_PER_GROUP
            {
                return Err(limit_error());
            }
            entries_left -= entries.len();
            result.push(SyncedFolderOrderGroup {
                mirror_dir_name: mirror.clone(),
                parent_rel_path: parent.clone(),
                entries,
                updated_at: version.map_or(0, |v| v.updated_at),
                device_id: version.map_or_else(|| device.into(), |v| v.device_id.clone()),
            });
        }
    }
    // Check the same encoded limit used by the decoder, so no successful upload silently loses orders.
    if serde_json::to_vec(&result)
        .map_err(|_| limit_error())?
        .len()
        > MAX_PAYLOAD_BYTES
    {
        return Err(limit_error());
    }
    Ok(result)
}

fn limit_error() -> IpcError {
    IpcError::new(
        "folder_order_sync_limit",
        "已选镜像的排序组或条目超过快照上限。",
    )
}

fn leaf(path: &str) -> Option<String> {
    Path::new(path).file_name()?.to_str().map(str::to_lowercase)
}

fn mappings(roots: &[MediaRoot], bindings: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut mapped = BTreeMap::new();
    let mut candidates: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for root in roots {
        if let Some(mirror) = bindings.get(&root.root_id) {
            mapped.insert(mirror.to_lowercase(), root.root_id.clone());
        } else if let Some(name) = leaf(&root.display_path) {
            candidates.entry(name).or_default().push(&root.root_id);
        }
    }
    for (name, ids) in candidates {
        if let [id] = ids.as_slice() {
            mapped.entry(name).or_insert_with(|| (*id).to_owned());
        }
    }
    mapped
}

pub(crate) fn apply(
    data: &Path,
    db: &AppDb,
    library: &str,
    bindings: &BTreeMap<String, String>,
    incoming: OrderWinners,
) -> Result<bool, IpcError> {
    if incoming.is_empty() {
        return Ok(false);
    }
    let roots = mappings(&db.mounted_roots()?, bindings);
    let authorized: BTreeSet<_> = bindings.values().map(|name| name.to_lowercase()).collect();
    let mut order = FolderOrder::load(data)?;
    let mut winners = order.pending_by_mirror.remove(library).unwrap_or_default();
    let previous = winners.clone();
    for (mirror, groups) in incoming {
        if authorized.contains(&mirror) {
            for group in groups.into_values() {
                merge_group(&mut winners, group);
            }
        }
    }
    let mut changed = false;
    let mut pending = OrderWinners::new();
    for (mirror, groups) in winners {
        if let Some(root) = roots.get(&mirror) {
            for group in groups.into_values() {
                changed |= update(&mut order, root, group);
            }
        } else {
            pending.insert(mirror, groups);
        }
    }
    let pending_changed = previous != pending;
    if !pending.is_empty() {
        order.pending_by_mirror.insert(library.into(), pending);
    }
    if changed || pending_changed {
        order.save(data)?;
    }
    Ok(changed)
}

fn update(order: &mut FolderOrder, root: &str, group: SyncedFolderOrderGroup) -> bool {
    let parent = key(&group.parent_rel_path);
    let version = OrderVersion {
        updated_at: group.updated_at,
        device_id: group.device_id,
    };
    let versions = order.group_versions.entry(root.into()).or_default();
    if versions.get(&parent).is_some_and(|local| *local >= version) {
        return false;
    }
    versions.insert(parent.clone(), version);
    let positions = group
        .entries
        .into_iter()
        .map(|e| (key(&e.name), e.seq))
        .collect();
    order
        .roots
        .entry(root.into())
        .or_default()
        .insert(parent, positions);
    true
}

pub fn mount_root(state: &AppState, path: &Path) -> Result<RootInfo, IpcError> {
    super::serialized(state, || mount_root_locked(state, path))
}

// Also used by drag-in mounting, which already holds the shared import slot.
pub(crate) fn mount_root_locked(state: &AppState, path: &Path) -> Result<RootInfo, IpcError> {
    let library = state
        .settings
        .read()
        .unwrap()
        .sync
        .library_id
        .clone()
        .unwrap_or_else(|| state.device_id.clone());
    let mut order = FolderOrder::load(&state.data_dir)?;
    let candidate = crate::media::paths::validate_root(path, &state.data_dir)?;
    state.root_scope.check_mount(&candidate.path_key)?;
    let root = state.db.add_validated_root(candidate)?;
    let Some(name) = leaf(&root.display_path) else {
        return Ok(root);
    };
    if !order
        .pending_by_mirror
        .get(&library)
        .is_some_and(|groups| groups.contains_key(&name))
    {
        return Ok(root);
    }
    let mounts = state.db.mounted_roots()?;
    if mappings(&mounts, &BTreeMap::new()).get(&name) != Some(&root.root_id) {
        return Ok(root);
    }
    let pending = order.pending_by_mirror.get_mut(&library).unwrap();
    for group in pending.remove(&name).unwrap().into_values() {
        update(&mut order, &root.root_id, group);
    }
    if order.pending_by_mirror[&library].is_empty() {
        order.pending_by_mirror.remove(&library);
    }
    order.save(&state.data_dir)?;
    Ok(root)
}
