// 职责：由在线素材位置构建目录树，并验证卡片目录过滤条件。
// 输入：挂载根 UUID、已索引相对文件路径及可选的目录筛选。
// 输出：稳定排序的子目录与计数，以及与索引一致的目录键。
use std::collections::BTreeMap;

use super::AppDb;
use crate::{
    identity::validate_uuid,
    models::{FolderNode, IpcError},
};

type RootFolders = BTreeMap<String, FolderNode>;

impl AppDb {
    pub fn list_folders(&self, root_id: Option<String>) -> Result<Vec<FolderNode>, IpcError> {
        if let Some(id) = root_id.as_deref() {
            validate_uuid(id)?;
        }
        // Only query indexed rows. Empty filesystem folders and missing locations
        // contribute no nodes; direct-at-root files belong to no subdirectory.
        Ok(self.read(|conn| {
            let mut stmt = conn.prepare_cached(if root_id.is_some() {
                "SELECT root_id, rel_path FROM locations WHERE missing = 0 AND root_id = ?1"
            } else {
                "SELECT root_id, rel_path FROM locations WHERE missing = 0"
            })?;
            let mut rows = stmt.query(rusqlite::params_from_iter(root_id.iter()))?;
            let mut roots = BTreeMap::<String, RootFolders>::new();
            while let Some(row) = rows.next()? {
                let root: String = row.get(0)?;
                let path: String = row.get(1)?;
                // The scanner stores '/', including when running on Windows.
                if let Some((dir, _)) = path.rsplit_once('/') {
                    count_folders(roots.entry(root.clone()).or_default(), &root, dir);
                }
            }
            let mut nodes: Vec<_> = roots.into_values().flat_map(finish_root).collect();
            if !cfg!(windows) {
                // Preserve distinct case-sensitive paths while keeping the IPC sort case-insensitive.
                nodes.sort_by_cached_key(|node| (node.root_id.clone(), node.rel_dir.to_lowercase()));
            }
            Ok(nodes)
        })?)
    }
}

fn count_folders(folders: &mut RootFolders, root_id: &str, mut dir: &str) {
    let mut direct = true;
    loop {
        let (_, name) = dir.rsplit_once('/').unwrap_or(("", dir));
        let node = folders
            .entry(directory_key(dir))
            .or_insert_with(|| FolderNode {
                root_id: root_id.to_owned(),
                rel_dir: String::new(),
                parent_rel_dir: None,
                name: name.to_owned(),
                direct_count: 0,
                total_count: 0,
                modified_at: None,
            });
        // Pick a spelling independently of row order, even if older rows disagree on case.
        if name < node.name.as_str() {
            node.name = name.to_owned();
        }
        node.total_count = node.total_count.saturating_add(1);
        if direct {
            node.direct_count = node.direct_count.saturating_add(1);
        }
        let Some((parent, _)) = dir.rsplit_once('/') else {
            break;
        };
        dir = parent;
        direct = false;
    }
}

fn finish_root(mut folders: RootFolders) -> impl Iterator<Item = FolderNode> {
    // Iterate in lexical key order so a parent always precedes all its children.
    let keys = folders.keys().cloned().collect::<Vec<_>>();
    for key in keys {
        let parent = key
            .rsplit_once('/')
            .map(|(parent_key, _)| folders[parent_key].rel_dir.clone());
        let node = folders
            .get_mut(&key)
            .expect("key was collected from folders");
        node.rel_dir = match &parent {
            Some(parent) => format!("{parent}/{}", node.name),
            None => node.name.clone(),
        };
        node.parent_rel_dir = parent;
    }
    folders.into_values()
}

/// Validate the IPC path using Windows separators; the result is only a SQL key, never an I/O path.
pub(super) fn normalize_folder_filter(path: &str) -> Result<String, IpcError> {
    let invalid = || {
        IpcError::new(
            "invalid_path",
            "Expected a directory path relative to a mount.",
        )
    };
    if path.starts_with(['/', '\\']) || path.chars().any(char::is_control) {
        return Err(invalid());
    }
    let mut key = String::new();
    for part in path.split(['/', '\\']).filter(|part| !part.is_empty()) {
        if part.ends_with(['.', ' ']) || part.contains([':', '<', '>', '"', '|', '?', '*']) {
            return Err(invalid());
        }
        if !key.is_empty() {
            key.push('/');
        }
        key.push_str(&directory_key(part));
    }
    Ok(key)
}

fn directory_key(path: &str) -> String {
    // Keep this in step with media::paths::path_key (Windows Unicode lowercase).
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}
