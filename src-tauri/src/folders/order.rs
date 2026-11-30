// 职责：按挂载根和父目录保存独立的浮点排序键，键稠密时归一化。
// 输入：目录排序文件、当前兄弟目录及用户指定插入位置。
// 输出：稳定顺序和原子提交的本地 JSON。
use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, Serialize};

pub(super) use super::order_versions::OrderBranch;
use super::{
    order_versions::{GroupVersions, PendingGroups},
    paths::key,
};
use crate::{
    identity::validate_uuid,
    models::{ExtraJson, IpcError},
};

const FILE_NAME: &str = "folder_order.json";
const STEP: f64 = 1024.0;
pub(super) type Positions = BTreeMap<String, f64>;
pub(super) type Groups = BTreeMap<String, Positions>;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct FolderOrder {
    version: u32,
    pub(super) roots: BTreeMap<String, Groups>,
    pub(super) group_versions: GroupVersions,
    pub(super) pending_by_mirror: PendingGroups,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    historical_imported_at: BTreeMap<String, i64>,
    #[serde(flatten)]
    extra: ExtraJson,
}

impl FolderOrder {
    pub(crate) fn load(data: &Path) -> Result<Self, IpcError> {
        match fs::File::open(data.join(FILE_NAME)) {
            Ok(file) => {
                let order: Self =
                    serde_json::from_reader(io::BufReader::new(file)).map_err(read_error)?;
                if order.version != 1
                    || order.roots.keys().any(|root| validate_uuid(root).is_err())
                    || order
                        .historical_imported_at
                        .iter()
                        .any(|(root, at)| validate_uuid(root).is_err() || *at <= 0)
                    || !order.valid_group_versions()
                {
                    return Err(read_error(()));
                }
                Ok(order)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self {
                version: 1,
                ..Self::default()
            }),
            Err(err) => Err(read_error(err)),
        }
    }

    pub(crate) fn save(&self, data: &Path) -> Result<(), IpcError> {
        super::write_json(data, FILE_NAME, self)
            .map_err(|_| IpcError::new("folder_order_write", "无法保存文件夹顺序，原顺序未更改。"))
    }

    pub(crate) fn historical_import_done(&self, root_id: &str) -> bool {
        self.historical_imported_at.contains_key(root_id)
    }

    pub(crate) fn mark_historical_import(&mut self, root_id: String) {
        self.historical_imported_at
            .insert(root_id, crate::db::notes::unix_ms());
    }

    pub(super) fn compare(&self, root: &str, parent: &str, a: &str, b: &str) -> std::cmp::Ordering {
        let positions = self.roots.get(root).and_then(|p| p.get(&key(parent)));
        let rank = |n| {
            positions
                .and_then(|group| group.get(&key(n)))
                .copied()
                .unwrap_or(f64::INFINITY)
        };
        rank(a)
            .total_cmp(&rank(b))
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
            .then_with(|| a.cmp(b))
    }

    /// Import ranks only for existing visible siblings; keep unrelated siblings in their prior order.
    pub(crate) fn import_siblings(
        &mut self,
        root_id: &str,
        root: &super::paths::PinnedDir,
        parent: &str,
        imported: &[String],
        device_id: &str,
    ) -> Result<Option<u32>, IpcError> {
        let mut checked = root.clone();
        if checked.descend(parent).is_err() {
            return Ok(None);
        }
        let Ok(siblings) = super::tree::siblings(&checked, self, root_id) else {
            return Ok(None);
        };
        let mut local = BTreeMap::new();
        for leaf in &siblings {
            local
                .entry(leaf.to_lowercase())
                .and_modify(|name| *name = None)
                .or_insert_with(|| Some(leaf.clone()));
        }
        let ordered: Vec<_> = imported
            .iter()
            .filter_map(|leaf| local.remove(&leaf.to_lowercase()).flatten())
            .map(|leaf| key(&leaf))
            .collect();
        if ordered.is_empty() {
            return Ok(None);
        }
        let included: std::collections::HashSet<_> = ordered.iter().collect();
        let parent = key(&checked.rel);
        let positions = self
            .roots
            .get(root_id)
            .and_then(|groups| groups.get(&parent));
        // Keep local-only (including unavailable) keys untouched. Only place the
        // imported siblings before the minimum known unrelated visible rank.
        let mut rank = siblings
            .iter()
            .map(|leaf| key(leaf))
            .filter(|leaf| !included.contains(leaf))
            .filter_map(|leaf| positions.and_then(|p| p.get(&leaf)).copied())
            .min_by(f64::total_cmp)
            .unwrap_or(ordered.len() as f64 * STEP);
        let mut next = Vec::with_capacity(ordered.len());
        for leaf in ordered.iter().rev() {
            let previous = rank - STEP;
            rank = if previous < rank {
                previous
            } else {
                rank.next_down()
            };
            if !rank.is_finite() {
                return Ok(None);
            }
            next.push((leaf, rank));
        }
        if positions.is_some_and(|positions| {
            next.iter()
                .all(|(leaf, rank)| positions.get(*leaf) == Some(rank))
        }) {
            return Ok(None);
        }
        self.touch_groups(root_id, [&parent], device_id)?;
        self.roots
            .entry(root_id.into())
            .or_default()
            .entry(parent)
            .or_default()
            .extend(next.into_iter().map(|(leaf, rank)| (leaf.clone(), rank)));
        Ok(Some(ordered.len() as u32))
    }

    pub(super) fn insert(
        &mut self,
        root: &str,
        parent: &str,
        siblings: &[String],
        item: &str,
        before: Option<&str>,
        device_id: &str,
    ) -> Result<(), IpcError> {
        let parent = key(parent);
        let item = key(item);
        let siblings = siblings
            .iter()
            .map(|s| key(s))
            .filter(|s| s != &item)
            .collect::<Vec<_>>();
        let index = match before.map(key) {
            Some(anchor) => siblings
                .iter()
                .position(|s| s == &anchor)
                .ok_or_else(super::paths::invalid)?,
            None => siblings.len(),
        };
        self.touch_groups(root, [&parent], device_id)?;
        let group = self
            .roots
            .entry(root.into())
            .or_default()
            .entry(parent)
            .or_default();
        // Keep the previous keys unless a newly discovered or exhausted interval requires rebalancing.
        if siblings.iter().any(|s| !group.contains_key(s)) {
            rebalance(group, &siblings);
        }
        let neighbors = |positions: &Positions| {
            let a = index
                .checked_sub(1)
                .and_then(|i| siblings.get(i))
                .and_then(|s| positions.get(s))
                .copied();
            let b = siblings.get(index).and_then(|s| positions.get(s)).copied();
            (a, b)
        };
        let (a, b) = neighbors(group);
        let rank = midpoint(a, b).unwrap_or_else(|| {
            rebalance(group, &siblings);
            let (a, b) = neighbors(group);
            midpoint(a, b).expect("bounded vector cannot exhaust a fresh ordering interval")
        });
        group.insert(item, rank);
        Ok(())
    }
}

fn midpoint(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    let rank = match (a, b) {
        (Some(a), Some(b)) => a / 2.0 + b / 2.0,
        (Some(a), None) => a + STEP,
        (None, Some(b)) => b - STEP,
        (None, None) => 0.0,
    };
    (rank.is_finite() && a.is_none_or(|a| rank > a) && b.is_none_or(|b| rank < b)).then_some(rank)
}

fn rebalance(group: &mut Positions, siblings: &[String]) {
    group.clear();
    group.extend(
        siblings
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as f64 * STEP)),
    );
}

fn read_error(_: impl std::fmt::Debug) -> IpcError {
    IpcError::new(
        "folder_order_read",
        "本地文件夹顺序记录无法读取或版本不受支持。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_float_keys_trigger_renormalization() {
        let mut order = FolderOrder::default();
        order.roots.entry("root".into()).or_default().insert(
            "".into(),
            BTreeMap::from([("a".into(), 1.0), ("b".into(), 1.0 + f64::EPSILON)]),
        );
        order
            .insert(
                "root",
                "",
                &["a".into(), "b".into()],
                "c",
                Some("b"),
                "00000000-0000-4000-8000-000000000001",
            )
            .unwrap();
        assert!(order.compare("root", "", "a", "c").is_lt());
        assert!(order.compare("root", "", "c", "b").is_lt());
    }
}
