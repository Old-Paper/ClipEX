// 职责：为本地目录顺序记录组时钟，并搬移子树排序时留下清空记录。
// 输入：本机身份、现有组版本和待移除或还原的目录分支。
// 输出：严格递增的版本、源组清空记录及目标组排序键。
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{
    order::{FolderOrder, Groups},
    paths::{join, key, split, suffix},
};
use crate::{
    db::notes::unix_ms, identity::validate_uuid, models::IpcError,
    sync::folder_order_payload::SyncedFolderOrderGroup,
};

pub(super) type GroupVersions = BTreeMap<String, BTreeMap<String, OrderVersion>>;
type MirrorGroups = BTreeMap<String, BTreeMap<String, SyncedFolderOrderGroup>>;
pub(super) type PendingGroups = BTreeMap<String, MirrorGroups>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OrderVersion {
    pub(super) updated_at: i64,
    pub(super) device_id: String,
}

impl Default for OrderVersion {
    fn default() -> Self {
        Self {
            updated_at: -1,
            device_id: String::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OrderBranch {
    pub(super) rank: Option<f64>,
    subtree: Groups,
}

impl FolderOrder {
    pub(super) fn valid_group_versions(&self) -> bool {
        self.group_versions.iter().all(|(root, groups)| {
            validate_uuid(root).is_ok()
                && groups
                    .values()
                    .all(|v| v.updated_at >= 0 && validate_uuid(&v.device_id).is_ok())
        })
    }

    pub(super) fn touch_groups<'a>(
        &mut self,
        root: &str,
        parents: impl IntoIterator<Item = &'a String>,
        device_id: &str,
    ) -> Result<(), IpcError> {
        validate_uuid(device_id)?;
        let now = unix_ms();
        let previous = self.group_versions.get(root);
        let mut next = BTreeMap::new();
        for parent in parents {
            let updated_at = match previous.and_then(|groups| groups.get(parent)) {
                Some(version) => next_clock(now, version.updated_at)?,
                None => now,
            };
            next.insert(
                parent.clone(),
                OrderVersion {
                    updated_at,
                    device_id: device_id.into(),
                },
            );
        }
        self.group_versions
            .entry(root.into())
            .or_default()
            .extend(next);
        Ok(())
    }

    pub(super) fn take(
        &mut self,
        root: &str,
        rel: &str,
        device_id: &str,
    ) -> Result<OrderBranch, IpcError> {
        let (parent, leaf) = split(rel);
        let parent = key(parent);
        let rel = key(rel);
        let groups = self.roots.get(root);
        let moved: Vec<_> = groups
            .into_iter()
            .flatten()
            .filter_map(|(path, group)| {
                let tail = suffix(&rel, path)?;
                (!group.is_empty()).then(|| (path.clone(), tail.trim_start_matches('/').to_owned()))
            })
            .collect();
        self.touch_groups(
            root,
            std::iter::once(&parent).chain(moved.iter().map(|(p, _)| p)),
            device_id,
        )?;
        let groups = self.roots.entry(root.into()).or_default();
        let rank = groups.entry(parent).or_default().remove(&key(leaf));
        let subtree = moved
            .into_iter()
            .map(|(path, tail)| (tail, std::mem::take(groups.get_mut(&path).unwrap())))
            .collect();
        Ok(OrderBranch { rank, subtree })
    }

    pub(super) fn attach(
        &mut self,
        root: &str,
        rel: &str,
        branch: OrderBranch,
        device_id: &str,
    ) -> Result<(), IpcError> {
        let (parent, leaf) = split(rel);
        let parent = key(parent);
        let rel = key(rel);
        let subtree: Groups = branch
            .subtree
            .into_iter()
            .map(|(tail, positions)| {
                let path = if tail.is_empty() {
                    rel.clone()
                } else {
                    join(&rel, &tail)
                };
                (path, positions)
            })
            .collect();
        self.touch_groups(
            root,
            std::iter::once(&parent).chain(subtree.keys()),
            device_id,
        )?;
        let groups = self.roots.entry(root.into()).or_default();
        let siblings = groups.entry(parent).or_default();
        if let Some(rank) = branch.rank {
            siblings.insert(key(leaf), rank);
        }
        groups.extend(subtree);
        Ok(())
    }
}

fn next_clock(now: i64, observed: i64) -> Result<i64, IpcError> {
    let successor = observed.checked_add(1).ok_or_else(|| {
        IpcError::new(
            "folder_order_clock",
            "文件夹排序时钟已达到上限，未更改顺序。",
        )
    })?;
    Ok(now.max(successor))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "00000000-0000-4000-8000-000000000001";
    const LOCAL: &str = "00000000-0000-4000-8000-000000000002";
    const REMOTE: &str = "00000000-0000-4000-8000-000000000003";

    fn order_with_branch() -> FolderOrder {
        serde_json::from_value(serde_json::json!({
            "version": 1,
            "roots": { ROOT: { "": { "source": 24.0 }, "source": { "child": 48.0 } } },
            "extra_field": "retained"
        }))
        .unwrap()
    }

    fn remote_version(updated_at: i64) -> OrderVersion {
        OrderVersion {
            updated_at,
            device_id: REMOTE.to_owned(),
        }
    }

    #[test]
    fn moves_ranks_and_keeps_old_tombstones_on_disk() {
        let data = tempfile::tempdir().unwrap();
        let mut order = order_with_branch();
        assert!(order.group_versions.is_empty());
        assert!(order.pending_by_mirror.is_empty());
        let observed = unix_ms() + 10_000;
        order.group_versions.insert(
            ROOT.into(),
            BTreeMap::from([
                (String::new(), remote_version(observed)),
                ("source".into(), remote_version(observed)),
                ("other/destination".into(), remote_version(observed)),
            ]),
        );
        let branch = order.take(ROOT, "source", LOCAL).unwrap();
        order
            .attach(ROOT, "other/destination", branch, LOCAL)
            .unwrap();
        order.save(data.path()).unwrap();
        let order = FolderOrder::load(data.path()).unwrap();
        let groups = &order.roots[ROOT];
        assert!(groups[""].is_empty());
        assert!(groups["source"].is_empty());
        assert_eq!(groups["other"]["destination"], 24.0);
        assert_eq!(groups["other/destination"]["child"], 48.0);
        for parent in ["", "source", "other/destination"] {
            assert_eq!(order.group_versions[ROOT][parent].updated_at, observed + 1);
        }
        for parent in ["", "source", "other", "other/destination"] {
            assert_eq!(order.group_versions[ROOT][parent].device_id, LOCAL);
        }
        assert_eq!(
            serde_json::to_value(order).unwrap()["extra_field"],
            "retained"
        );
    }

    #[test]
    fn overflow_in_a_branch_leaves_all_groups_and_versions_unchanged() {
        let mut order = order_with_branch();
        order.group_versions.insert(
            ROOT.into(),
            BTreeMap::from([("source".into(), remote_version(i64::MAX))]),
        );
        let before = serde_json::to_value(&order).unwrap();
        let err = order.take(ROOT, "source", LOCAL).err().unwrap();
        assert_eq!(err.code, "folder_order_clock");
        assert_eq!(serde_json::to_value(&order).unwrap(), before);
    }

    #[test]
    fn local_insert_wins_over_observed_clock_even_when_wall_clock_is_behind() {
        let mut order = order_with_branch();
        let observed = unix_ms() + 10_000;
        order.group_versions.insert(
            ROOT.into(),
            BTreeMap::from([(String::new(), remote_version(observed))]),
        );
        order
            .insert(ROOT, "", &["source".into()], "new", Some("source"), LOCAL)
            .unwrap();
        let version = &order.group_versions[ROOT][""];
        assert_eq!(version.updated_at, observed + 1);
        assert_eq!(version.device_id, LOCAL);
        assert!(order.compare(ROOT, "", "new", "source").is_lt());
    }
}
