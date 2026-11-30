// 职责：捕获完整逻辑 SQLite 行与临时目录中原件的字节。
// 输入：临时测试数据库和库目录。
// 输出：稳定排序的快照，不依赖 rowid、文件时间或 SQLite WAL 布局。
use super::Case;
use rusqlite::types::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(super) type Rows = Vec<Vec<Value>>;

#[derive(Debug, PartialEq)]
pub(super) struct Snapshot {
    pub db: BTreeMap<String, Rows>,
    pub tree: BTreeMap<PathBuf, Option<Vec<u8>>>,
    pub journal: Option<Vec<u8>>,
    pub queue: serde_json::Value,
}

impl Snapshot {
    pub(super) fn capture(case: &Case) -> Self {
        let conn = connection(case);
        conn.execute_batch(
            "CREATE VIRTUAL TABLE temp.note_terms USING fts5vocab(main,note_fts,instance)",
        )
        .unwrap();
        let db = (|| -> rusqlite::Result<_> {
            let tx = conn.unchecked_transaction()?;
            let mut tables = tx.prepare("SELECT name FROM sqlite_schema WHERE type='table' UNION ALL SELECT 'temp.note_terms'")?;
            let mut result = BTreeMap::new();
            for name in tables.query_map([], |r| r.get::<_, String>(0))? {
                let name = name?;
                let quoted = if name == "temp.note_terms" { "note_terms".to_owned() } else { name.replace('"', "\"\"") };
                let mut query = tx.prepare(&format!("SELECT * FROM \"{quoted}\""))?;
                let cols = query.column_count();
                let mut rows = query
                    .query_map([], |r| (0..cols).map(|i| r.get(i)).collect())?
                    .collect::<rusqlite::Result<Rows>>()?;
                rows.sort_by_cached_key(|row| format!("{row:?}"));
                result.insert(name, rows);
            }
            Ok(result)
        })()
        .unwrap();
        let mut tree = BTreeMap::new();
        visit(&case.f.library, &case.f.library, &mut tree);
        let journal = match fs::read(case.f.data_dir.join("mcp-private/mcp_undo.json")) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("reading journal: {e}"),
        };
        let queue = serde_json::to_value(case.ai.queue_view()).unwrap();
        Self {
            db,
            tree,
            journal,
            queue,
        }
    }

    pub(super) fn same(&self, case: &Case) {
        let after = Self::capture(case);
        self.same_db(&after);
        assert_eq!(self.tree, after.tree, "physical tree changed");
        assert_eq!(self.journal, after.journal, "undo journal changed");
        assert_eq!(self.queue, after.queue, "AI queue changed");
    }

    pub(super) fn same_db(&self, after: &Self) {
        assert_eq!(
            self.db.keys().collect::<Vec<_>>(),
            after.db.keys().collect::<Vec<_>>()
        );
        for (name, rows) in &self.db {
            assert!(rows == &after.db[name], "database rows changed in {name}");
        }
    }
}

pub(super) fn connection(case: &Case) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        case.f.data_dir.join("library.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

fn visit(root: &Path, dir: &Path, tree: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap().to_path_buf();
        let kind = entry.file_type().unwrap();
        assert!(!kind.is_symlink());
        if kind.is_dir() {
            tree.insert(rel, None);
            visit(root, &path, tree);
        } else {
            assert!(kind.is_file());
            tree.insert(rel, Some(fs::read(path).unwrap()));
        }
    }
}
