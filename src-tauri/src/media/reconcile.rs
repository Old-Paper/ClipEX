// 职责：为完整采样结果分配已有或新建的素材身份。
// 输入：在线及缺失快照、已知与新观察到的内容键。
// 输出：穷尽本轮候选后的缺失名单及保守的一对一匹配。
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use crate::db::index::Indexed;

use super::ignore_rules::{ignored_path_for_scan, is_ignored_path};

pub(super) fn ignored_candidates(
    history: &[Indexed],
    root_id: &str,
    root: &Path,
    ignore_sidecar_files: bool,
) -> Vec<String> {
    let ignored_root = is_ignored_path(root, true);
    history
        .iter()
        .filter(|row| row.root_id == root_id && !crate::folders::is_trash_location(&row.rel_path))
        .filter(|row| {
            ignored_root
                || super::ignore_rules::ignored_at(
                    &root.join(&row.rel_path),
                    false,
                    ignore_sidecar_files,
                    root,
                )
        })
        .map(|row| row.id.clone())
        .collect()
}

pub(super) type Content<'a> = (i64, &'a str);

pub(super) struct Reconcile<'a> {
    live: HashSet<Content<'a>>,
    missing: HashMap<Content<'a>, Vec<&'a Indexed>>,
    incoming: HashMap<Content<'a>, usize>,
    pub missing_ids: Vec<String>,
}

impl<'a> Reconcile<'a> {
    pub fn new(
        history: impl Iterator<Item = &'a Indexed>,
        lost_ids: &HashSet<&str>,
        ignore_sidecar_files: bool,
        incoming: impl Iterator<Item = Content<'a>>,
    ) -> Self {
        let mut plan = Self {
            live: HashSet::new(),
            missing: HashMap::new(),
            incoming: HashMap::new(),
            missing_ids: Vec::new(),
        };
        for row in history {
            if crate::folders::is_trash_location(&row.rel_path)
                || ignored_path_for_scan(Path::new(&row.rel_path), false, ignore_sidecar_files)
            {
                continue;
            }
            let lost = lost_ids.contains(row.id.as_str());
            let key = (row.stamp.size, row.fingerprint.as_str());
            if row.missing || lost {
                plan.missing.entry(key).or_default().push(row);
                if lost {
                    plan.missing_ids.push(row.id.clone());
                }
            } else {
                plan.live.insert(key);
            }
        }
        for key in incoming {
            *plan.incoming.entry(key).or_default() += 1;
        }
        plan
    }

    pub fn pick(&self, key: Content<'a>) -> (Option<&'a Indexed>, bool) {
        let Some(old) = self.missing.get(&key) else {
            return (None, false);
        };
        if self.live.contains(&key) || old.len() != 1 || self.incoming.get(&key) != Some(&1) {
            return (None, true);
        }
        (Some(old[0]), false)
    }
}
