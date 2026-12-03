// 职责：从磁盘列出普通目录，并按本地顺序输出含索引计数的树。
// 输入：挂载根、目录顺序与 SQLite 中的在线相对位置。
// 输出：含空目录的稳定前序列表；不可访问的根或分支不展示。
use std::{collections::HashMap, fs};

use super::{
    mounted,
    order::FolderOrder,
    paths::{ignored, join, key, name, split, PinnedDir},
};
use crate::{
    db::MediaRoot,
    models::{FolderNode, IpcError},
    state::AppState,
};

pub fn list_folders(
    state: &AppState,
    root_id: Option<String>,
) -> Result<Vec<FolderNode>, IpcError> {
    let roots = match root_id {
        Some(id) => vec![mounted(state, &id)?],
        None => state.db.mounted_roots()?,
    };
    let order = FolderOrder::load(&state.data_dir)?;
    let mut visible = Vec::new();
    for root in roots {
        let Ok(checked) = PinnedDir::root(&root, &state.data_dir) else {
            continue;
        };
        let mut counts = HashMap::<String, (u32, u32)>::new();
        for path in state.db.online_folder_paths(&root.root_id)? {
            if super::paths::relative(&path).is_err() {
                continue;
            }
            let (parent, _) = split(&path);
            if parent.is_empty() {
                continue;
            }
            let parent = key(parent);
            let value = counts.entry(parent.clone()).or_default();
            value.0 = value.0.saturating_add(1);
            value.1 = value.1.saturating_add(1);
            let mut node = parent.as_str();
            while let Some((ancestor, _)) = node.rsplit_once('/') {
                let entry = counts.entry(ancestor.into()).or_default();
                entry.1 = entry.1.saturating_add(1);
                node = ancestor;
            }
        }
        let mut tree = Tree {
            root: &root,
            order: &order,
            counts,
            visible: &mut visible,
        };
        tree.collect(checked, 0);
    }
    Ok(visible)
}

struct Tree<'a> {
    root: &'a MediaRoot,
    order: &'a FolderOrder,
    counts: HashMap<String, (u32, u32)>,
    visible: &'a mut Vec<FolderNode>,
}

impl Tree<'_> {
    fn collect(&mut self, parent: PinnedDir, depth: usize) {
        // Avoid unbounded open handles or stack depth for externally-created deep trees.
        if depth >= 512 {
            return;
        }
        let Ok(entries) = children(&parent, self.order, &self.root.root_id) else {
            return;
        };
        for (leaf, modified_at) in entries {
            let rel_dir = join(&parent.rel, &leaf);
            let mut child = parent.clone();
            if child.child(&leaf, false).is_err() {
                continue;
            }
            let (direct_count, total_count) =
                self.counts.get(&key(&rel_dir)).copied().unwrap_or_default();
            self.visible.push(FolderNode {
                root_id: self.root.root_id.clone(),
                rel_dir,
                name: leaf,
                parent_rel_dir: (!parent.rel.is_empty()).then(|| parent.rel.clone()),
                direct_count,
                total_count,
                modified_at,
            });
            self.collect(child, depth + 1);
        }
    }
}

fn children(
    parent: &PinnedDir,
    order: &FolderOrder,
    root_id: &str,
) -> Result<Vec<(String, Option<String>)>, IpcError> {
    let mut children = Vec::new();
    let depth = std::path::Path::new(&parent.rel).components().count();
    let mount = parent
        .path
        .ancestors()
        .nth(depth)
        .ok_or_else(super::paths::invalid)?;
    for child in fs::read_dir(&parent.path)? {
        let Ok(child) = child else { continue };
        if !child.file_type().is_ok_and(|ty| ty.is_dir()) {
            continue;
        }
        let path = child.path();
        if crate::media::ignore_rules::ignored_at(&path, true, true, mount) {
            continue;
        }
        let Ok(leaf) = child.file_name().into_string() else {
            continue;
        };
        if name(&leaf).is_err() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(child.path()) else {
            continue;
        };
        if !meta.is_dir() || ignored(&meta) {
            continue;
        }
        children.push((leaf, meta.modified().ok().and_then(super::paths::timestamp)));
    }
    children.sort_by(|a, b| order.compare(root_id, &parent.rel, &a.0, &b.0));
    Ok(children)
}

pub(super) fn siblings(
    parent: &PinnedDir,
    order: &FolderOrder,
    root_id: &str,
) -> Result<Vec<String>, IpcError> {
    Ok(children(parent, order, root_id)?
        .into_iter()
        .map(|(name, _)| name)
        .collect())
}

pub fn list_subfolder_covers(
    state: &AppState,
    root_id: String,
    folder_rel: Option<String>,
) -> Result<Vec<crate::models::SubfolderCover>, IpcError> {
    let root = mounted(state, &root_id)?;
    let Ok(mut parent) = PinnedDir::root(&root, &state.data_dir) else {
        return Ok(Vec::new());
    };
    parent.descend(folder_rel.as_deref().unwrap_or_default())?;
    let order = FolderOrder::load(&state.data_dir)?;
    let mut covers = Vec::new();
    for name in siblings(&parent, &order, &root_id)? {
        let mut child = parent.clone();
        if child.child(&name, false).is_ok() {
            covers.push(crate::models::SubfolderCover {
                name,
                rel_dir: child.rel,
                total_count: 0,
                cover_asset_id: None,
                cover_kind: None,
                thumb_rel_path: None,
            });
        }
    }
    state
        .db
        .populate_subfolder_covers(&root, &mut covers, &state.data_dir)?;
    Ok(covers)
}
