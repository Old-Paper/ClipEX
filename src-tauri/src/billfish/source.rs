// 职责：解析 Billfish 实际表、父子路径及匹配所需的可导入记录。
// 输入：仅指向临时副本的只读 SQLite 连接。
// 输出：过滤隐藏／已回收等条目后的文件、文件夹和标签引用。
use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{types::ValueRef, Connection};

use crate::{
    db::tags::normalize_tag,
    folders::paths::{join, name, relative},
};

#[derive(Default)]
pub(super) struct Library {
    pub files: Vec<SourceFile>,
    pub folders: Vec<SourceFolder>,
}

pub(super) struct SourceFile {
    /// None also represents an otherwise valid file below an ambiguous source folder.
    pub key: Option<String>,
    pub note: Option<String>,
    pub rating: Option<u8>,
    pub tags: BTreeSet<String>,
}

pub(super) struct SourceFolder {
    pub id: i64,
    pub path: String,
    pub seq: f64,
}

struct Node {
    pid: i64,
    leaf: String,
    enabled: bool,
}

pub(super) fn windows_key(s: &str) -> String {
    s.replace('\\', "/").to_lowercase()
}

pub(super) fn parse(conn: &Connection) -> rusqlite::Result<Library> {
    let (folders, paths) = read_folders(conn)?;
    let tag_paths = read_tags(conn)?;
    let mut bindings = read_bindings(conn, &tag_paths)?;
    let mut names = HashSet::new();
    let mut ambiguous = HashSet::new();
    for folder in paths.values().filter_map(Option::as_deref) {
        let key = windows_key(folder);
        if !names.insert(key.clone()) {
            ambiguous.insert(key);
        }
    }
    let folders = folders
        .into_iter()
        .filter(|folder| !has_ambiguous_parent(&folder.path, &ambiguous))
        .collect();
    let mut files = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT f.id,f.pid,f.name,u.note,u.score FROM bf_file f
         LEFT JOIN bf_material_userdata u ON u.file_id=f.id
         WHERE COALESCE(f.is_hide,0)=0 AND f.pid>=0
           AND NOT EXISTS (SELECT 1 FROM bf_material_v2 m
               WHERE m.file_id=f.id AND COALESCE(m.is_recycle,0)<>0)",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let pid = row.get(1)?;
        let Some(leaf) = text(row.get_ref(2)?)
            .filter(|leaf| !leaf.contains('/') && !leaf.is_empty() && relative(leaf).is_ok())
        else {
            continue;
        };
        let Some(parent) = parent_path(&paths, pid) else {
            continue;
        };
        files.push(SourceFile {
            key: (!has_ambiguous_parent(parent, &ambiguous))
                .then(|| windows_key(&join(parent, leaf))),
            note: text(row.get_ref(3)?)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            rating: rating(row.get_ref(4)?),
            tags: bindings.remove(&id).unwrap_or_default(),
        });
    }
    Ok(Library { files, folders })
}

type Paths = HashMap<i64, Option<String>>;

fn read_folders(conn: &Connection) -> rusqlite::Result<(Vec<SourceFolder>, Paths)> {
    let mut stmt = conn.prepare(
        "SELECT id,pid,name,COALESCE(hide,0)=0 AND COALESCE(is_recycle,0)=0,seq FROM bf_folder",
    )?;
    let mut rows = stmt.query([])?;
    let mut nodes = HashMap::new();
    let mut order = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let leaf = text(row.get_ref(2)?).unwrap_or_default();
        nodes.insert(
            id,
            Node {
                pid: row.get(1)?,
                leaf: leaf.into(),
                enabled: row.get::<_, bool>(3)? && name(leaf).is_ok(),
            },
        );
        if let Some(seq) = number(row.get_ref(4)?).filter(|x| x.is_finite()) {
            order.push((id, seq));
        }
    }
    let paths = paths(&nodes);
    let order = order
        .into_iter()
        .filter_map(|(id, seq)| {
            if id <= 0 {
                return None;
            }
            parent_path(&paths, id).map(|path| SourceFolder {
                id,
                path: path.into(),
                seq,
            })
        })
        .collect();
    Ok((order, paths))
}

fn read_tags(conn: &Connection) -> rusqlite::Result<HashMap<i64, String>> {
    // Select only real tables with the documented columns, never similarly named views.
    let mut table = None;
    for candidate in ["bf_tag_v2", "bf_tag"] {
        let columns = columns(conn, candidate)?;
        if columns.is_empty() {
            continue;
        }
        let hierarchical = columns.contains("pid");
        if !columns.contains("id")
            || !columns.contains("name")
            || (candidate == "bf_tag_v2" && !hierarchical)
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        table = Some((candidate, hierarchical));
        break;
    }
    let Some((table, hierarchical)) = table else {
        return Ok(HashMap::new());
    };
    let parent = if hierarchical { "COALESCE(pid,0)" } else { "0" };
    let mut stmt = conn.prepare(&format!("SELECT id,{parent},name FROM {table}"))?;
    let mut rows = stmt.query([])?;
    let mut nodes = HashMap::new();
    while let Some(row) = rows.next()? {
        let name = text(row.get_ref(2)?).unwrap_or_default();
        let leaf = normalize_tag(name).ok().flatten();
        nodes.insert(
            row.get(0)?,
            Node {
                pid: row.get(1)?,
                enabled: leaf.is_some(),
                leaf: leaf.unwrap_or_default(),
            },
        );
    }
    let orphan_ids: Vec<_> = nodes
        .iter()
        .filter_map(|(&id, node)| (node.pid != 0 && !nodes.contains_key(&node.pid)).then_some(id))
        .collect();
    for id in orphan_ids {
        nodes.get_mut(&id).expect("collected node").pid = 0;
    }
    Ok(paths(&nodes)
        .into_iter()
        .filter_map(|(id, path)| Some((id, path?)))
        .collect())
}

fn columns(conn: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let is_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )?;
    if !is_table {
        return Ok(HashSet::new());
    }
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let rows = stmt.query_map([table], |r| r.get::<_, String>(0))?;
    rows.map(|name| name.map(|name| name.to_ascii_lowercase()))
        .collect()
}

fn read_bindings(
    conn: &Connection,
    tags: &HashMap<i64, String>,
) -> rusqlite::Result<HashMap<i64, BTreeSet<String>>> {
    let mut bindings = HashMap::<i64, BTreeSet<_>>::new();
    if tags.is_empty() || columns(conn, "bf_tag_join_file")?.is_empty() {
        return Ok(bindings);
    }
    let mut stmt = conn.prepare("SELECT file_id,tag_id FROM bf_tag_join_file")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(tag) = tags.get(&row.get::<_, i64>(1)?) {
            bindings.entry(row.get(0)?).or_default().insert(tag.clone());
        }
    }
    Ok(bindings)
}

fn paths(nodes: &HashMap<i64, Node>) -> Paths {
    let mut paths = Paths::new();
    for &id in nodes.keys().filter(|&&id| id > 0) {
        let mut trail = Vec::new();
        let mut visited = HashSet::new();
        let mut cursor = id;
        let mut parent = loop {
            if cursor == 0 {
                break Some(String::new());
            }
            if let Some(parent) = paths.get(&cursor) {
                break parent.clone();
            }
            if !visited.insert(cursor) || cursor < 0 {
                break None;
            }
            if trail.len() >= 512 {
                // A deep leaf does not make the shallower ancestors in its trail invalid.
                trail.clear();
                break None;
            }
            match nodes.get(&cursor).filter(|node| node.enabled) {
                Some(node) => {
                    trail.push(cursor);
                    cursor = node.pid;
                }
                None => break None,
            }
        };
        for key in trail.into_iter().rev() {
            parent = parent
                .filter(|p| p.bytes().filter(|&b| b == b'/').take(511).count() < 511)
                .map(|p| join(&p, &nodes[&key].leaf));
            paths.insert(key, parent.clone());
        }
        paths.entry(id).or_insert(parent);
    }
    paths
}

fn parent_path(paths: &Paths, pid: i64) -> Option<&str> {
    if pid == 0 {
        Some("")
    } else {
        paths.get(&pid)?.as_deref()
    }
}

fn has_ambiguous_parent(path: &str, ambiguous: &HashSet<String>) -> bool {
    let key = windows_key(path);
    let mut cursor = key.as_str();
    loop {
        if ambiguous.contains(cursor) {
            return true;
        }
        match cursor.rsplit_once('/') {
            Some((parent, _)) => cursor = parent,
            None => return false,
        }
    }
}

fn text(value: ValueRef<'_>) -> Option<&str> {
    match value {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok(),
        _ => None,
    }
}

fn number(value: ValueRef<'_>) -> Option<f64> {
    match value {
        ValueRef::Integer(n) => Some(n as f64),
        ValueRef::Real(n) => Some(n),
        _ => None,
    }
}

fn rating(value: ValueRef<'_>) -> Option<u8> {
    number(value)
        .filter(|n| n.fract() == 0.0 && (1.0..=5.0).contains(n))
        .map(|n| n as u8)
}
