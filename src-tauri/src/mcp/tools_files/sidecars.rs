// 职责：识别批量移动素材的同目录伴生文件并记录可逆文件身份。
// 输入：在线库根、主素材移动计划、物理目录及 SQLite 位置索引。
// 输出：伴生文件移动快照、展示路径及无法随迁的原因。
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    disk::{open, parent, split, Identity, Movement, Parent},
    state::{self, Item},
};
use crate::{
    folders::paths::{join, name, present, PinnedDir},
    mcp::tool_error::ToolError,
    media::{ignore_rules::is_sidecar_name, paths::path_key},
    models::IpcError,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Sidecar {
    pub(super) before: String,
    pub(super) after: String,
    pub(super) file: Identity,
}

impl Sidecar {
    pub(super) fn paths(&self, reverse: bool) -> (&str, &str) {
        if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        }
    }
}

#[derive(Serialize)]
struct Orphan<'a> {
    asset_id: &'a str,
    from: &'a str,
    to: &'a str,
    reason: &'static str,
}

pub(super) fn apply_error(id: &str, paths: (&str, &str)) -> ToolError {
    let orphan = Orphan {
        asset_id: id,
        from: paths.0,
        to: paths.1,
        reason: "move_failed",
    };
    ToolError::with_details(
        IpcError::new("mcp_sidecar_conflict", "伴生文件或其目标已变化，移动批次无法完成。"),
        json!({"orphan_sidecars": [orphan]}),
    )
}

fn checked_leaves<'a>(
    from: &'a str,
    to: &'a str,
    from_dir: &str,
    to_dir: &str,
) -> Option<(&'a str, &'a str)> {
    let (src, old) = split(from);
    let (dst, new) = split(to);
    (src == from_dir && dst == to_dir && old == new && is_sidecar_name(old) && name(old).is_ok())
        .then_some((old, new))
}

pub(super) fn is_at(item: &Item, here: &Parent, other: &Parent, after: bool) -> Result<bool, IpcError> {
    for sidecar in &item.sidecars {
        let (from, to) = sidecar.paths(after);
        let Some((leaf, target)) = checked_leaves(from, to, &here.rel, &other.rel) else {
            return Ok(false);
        };
        if open(&here.path.join(leaf), false, &item.id).is_ok_and(|(_, file)| file == sidecar.file)
            && (other.missing || !present(&other.path.join(target))?)
        {
            continue;
        }
        return Ok(false);
    }
    Ok(true)
}

pub(super) fn steps(
    tx: &Transaction<'_>,
    item: &Item,
    src: &Parent,
    dest: &Parent,
    reverse: bool,
    movements: &mut Vec<Movement>,
) -> Result<(), ToolError> {
    for sidecar in &item.sidecars {
        let paths = sidecar.paths(reverse);
        let error = || apply_error(&item.id, paths);
        let (old, new) = checked_leaves(paths.0, paths.1, &src.rel, &dest.rel).ok_or_else(error)?;
        let from = src.path.join(old);
        let to = dest.path.join(new);
        let (file, identity) = open(&from, true, &item.id).map_err(|_| error())?;
        if identity != sidecar.file
            || present(&to).map_err(|_| error())?
            || state::target_indexed(tx, &path_key(&from)?)?
            || state::target_indexed(tx, &path_key(&to)?)?
        {
            return Err(error());
        }
        movements.push(Movement {
            id: item.id.clone(),
            file,
            from,
            to,
            from_pin: Some(src.clone()),
            _to_pin: dest.clone(),
            sidecar_paths: Some((paths.0.into(), paths.1.into())),
        });
    }
    Ok(())
}

pub(super) fn collect(
    tx: &Transaction<'_>,
    root: &PinnedDir,
    items: &mut [Item],
    mut targets: HashSet<String>,
) -> Result<(Vec<Value>, Vec<Value>), IpcError> {
    let mut cache = HashMap::new();
    let mut sidecars = Vec::new();
    let mut orphans = Vec::new();
    for item in items {
        if item.before.rel == item.after.rel {
            continue;
        }
        let (src_dir, src_leaf) = split(&item.before.rel);
        let (dst_dir, _) = split(&item.after.rel);
        let src = parent(root.clone(), src_dir, false)?;
        let siblings = names(&mut cache, &src.path)?;
        for leaf in &siblings.sidecars {
            let (prefix, _) = leaf.rsplit_once('.').expect("sidecar extension");
            let prefix = filename_key(prefix);
            let full_match = prefix == filename_key(src_leaf);
            let short_match = prefix == filename_key(stem(src_leaf)) && !siblings.names.contains(&prefix);
            if !full_match && !short_match {
                continue;
            }
            let from = join(src_dir, leaf);
            let to = join(dst_dir, leaf);
            let orphan = |reason| json!(Orphan { asset_id: &item.id, from: &from, to: &to, reason });
            if short_match && siblings.stem_counts.get(&prefix).is_some_and(|n| *n > 1) {
                orphans.push(orphan("ambiguous_source"));
                continue;
            }
            let src_file = src.path.join(leaf);
            let dst_file = root.path.join(&to);
            if name(leaf).is_err() || state::target_indexed(tx, &path_key(&src_file)?)? {
                orphans.push(orphan("source_unavailable"));
                continue;
            }
            let dst_key = path_key(&dst_file)?;
            match present(&dst_file) {
                Ok(false) if !targets.contains(&dst_key) && !state::target_indexed(tx, &dst_key)? => {}
                Ok(_) => {
                    orphans.push(orphan("target_conflict"));
                    continue;
                }
                Err(_) => {
                    orphans.push(orphan("target_unavailable"));
                    continue;
                }
            }
            let Ok(file) = open_sidecar(&src_file, &item.id) else {
                orphans.push(orphan("source_unavailable"));
                continue;
            };
            targets.insert(dst_key);
            sidecars.push(json!({"asset_id":item.id,"from":from,"to":to}));
            item.sidecars.push(Sidecar { before: from, after: to, file });
        }
    }
    Ok((sidecars, orphans))
}

fn open_sidecar(path: &Path, id: &str) -> Result<Identity, IpcError> {
    // Open with DELETE access in the preview too, without moving anything.
    Ok(open(path, true, id)?.1)
}

#[derive(Default)]
struct Siblings {
    sidecars: Vec<String>,
    names: HashSet<String>,
    stem_counts: HashMap<String, usize>,
}

fn names<'a>(
    cache: &'a mut HashMap<std::path::PathBuf, Siblings>,
    path: &Path,
) -> Result<&'a Siblings, IpcError> {
    use std::collections::hash_map::Entry;
    Ok(match cache.entry(path.to_owned()) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => {
            let mut found = Siblings::default();
            for child in fs::read_dir(path)? {
                let Ok(leaf) = child?.file_name().into_string() else {
                    continue;
                };
                if is_sidecar_name(&leaf) {
                    found.sidecars.push(leaf);
                } else {
                    *found.stem_counts.entry(filename_key(stem(&leaf))).or_default() += 1;
                    found.names.insert(filename_key(&leaf));
                }
            }
            found.sidecars.sort();
            entry.insert(found)
        }
    })
}

fn stem(leaf: &str) -> &str {
    Path::new(leaf).file_stem().and_then(|s| s.to_str()).unwrap_or(leaf)
}

fn filename_key(leaf: &str) -> String {
    if cfg!(windows) {
        leaf.to_lowercase()
    } else {
        leaf.to_owned()
    }
}
