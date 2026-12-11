// 职责：离线验收 polish B2 四个新增 MCP 工具。
// 输入：合成素材、临时挂载与直接工具调度；不启动监听。
// 输出：写保护、预览零副作用、撤销、分组及排队断言。
use super::{engine::Engine, schema};
use crate::db::AppDb;
use rusqlite::{params, types::Value as Sql};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};
use uuid::Uuid;

const RIGHTS: &str = "clipex_batch_fill_rights";
const FOLDERS: &str = "clipex_manage_folders";
const DUPES: &str = "clipex_find_duplicates";
const AI: &str = "clipex_enqueue_ai_analyze";
const CERT: &str = "SYNTHETIC\r\n证书 ✓\r\n";

struct Fixture {
    _temp: tempfile::TempDir,
    engine: Engine,
    library: std::path::PathBuf,
    root: String,
    ids: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        let library = temp.path().join("library");
        fs::create_dir(&library).unwrap();
        let db = Arc::new(AppDb::open(&data.join("library.db")).unwrap());
        let root = db.add_root(&library, &data).unwrap().root_id;
        let device = Uuid::new_v4().to_string();
        let engine = Engine::new(
            db,
            data,
            Default::default(),
            Default::default(),
            None,
            device.clone(),
        );
        let mut f = Fixture {
            _temp: temp,
            engine,
            library,
            root,
            ids: Vec::new(),
        };
        for (rel, fingerprint, size, duration) in [
            ("sound/base.mp3", "same", 16, 1880),
            ("sound/Copy of base (2).MP3", "same", 16, 1929),
            ("sound/base - 副本.mp3", "", 16, 1930),
        ] {
            fs::create_dir_all(f.library.join("sound")).unwrap();
            fs::write(f.library.join(rel), [b'x'; 16]).unwrap();
            let id = Uuid::new_v4().to_string();
            let (db_id, root, device) = (id.clone(), f.root.clone(), device.clone());
            f.engine.db.writer().execute(move |conn| {
                let path_key: String = conn.query_row("SELECT path_key FROM roots WHERE root_id=?", [&root], |r| r.get(0))?;
                conn.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id) VALUES(?,?,?,1,?)", params![db_id,size,fingerprint,device])?;
                conn.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key) VALUES(?,?,?,?,1,?)", params![db_id,root,rel,rel.rsplit('/').next(),format!("{path_key}/{rel}").to_lowercase()])?;
                conn.execute("INSERT INTO media_meta(asset_id,media_type,ext,duration_ms,indexed_at) VALUES(?,'audio','mp3',?,1)", params![db_id,duration])?;
                Ok(())
            }).unwrap();
            f.ids.push(id);
        }
        f
    }

    fn call(&self, name: &str, args: Value) -> Value {
        self.engine.tool(name, args, true).unwrap()
    }

    fn undo(&self, result: &Value) -> Value {
        self.call("clipex_undo_batch", json!({"batch_id":result["batch_id"]}))
    }

    fn snapshot(&self) -> (DbSnapshot, DiskSnapshot, DiskSnapshot) {
        let db = self
            .engine
            .db
            .read(|conn| {
                let tables = conn
                    .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")?
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut snapshot = BTreeMap::new();
                for table in tables {
                    let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\""))?;
                    let cols = stmt.column_count();
                    let mut rows = stmt
                        .query_map([], |r| {
                            (0..cols)
                                .map(|col| r.get::<_, Sql>(col))
                                .collect::<Result<Vec<_>, _>>()
                        })?
                        .collect::<Result<Vec<_>, _>>()?;
                    rows.sort_by_cached_key(|row| format!("{row:?}"));
                    snapshot.insert(table, rows);
                }
                Ok(snapshot)
            })
            .unwrap();
        (
            db,
            tree(&self.library),
            tree(&self.engine.data.join("mcp-private")),
        )
    }
}

type DbSnapshot = BTreeMap<String, Vec<Vec<Sql>>>;
type DiskSnapshot = BTreeMap<std::path::PathBuf, Option<Vec<u8>>>;

fn tree(path: &Path) -> DiskSnapshot {
    fn walk(root: &Path, dir: &Path, entries: &mut DiskSnapshot) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            entries.insert(
                path.strip_prefix(root).unwrap().to_owned(),
                path.is_file().then(|| fs::read(&path).unwrap()),
            );
            if path.is_dir() {
                walk(root, &path, entries);
            }
        }
    }
    let mut entries = BTreeMap::new();
    if path.is_dir() {
        entries.insert(Default::default(), None);
        walk(path, path, &mut entries);
    }
    entries
}

#[test]
fn limits_write_gate_and_catalog() {
    let f = Fixture::new();
    assert_eq!(schema::tools().len(), 17);
    let snap = f.snapshot();
    for tool in [RIGHTS, FOLDERS, AI, "clipex_delete_assets"] {
        assert_eq!(
            f.engine
                .tool(tool, json!({"dry_run":true}), false)
                .unwrap_err()
                .base
                .code,
            "mcp_write_disabled"
        );
    }
    let ids = vec![f.ids[0].clone(); 201];
    for tool in [RIGHTS, AI] {
        assert!(f.engine.tool(tool, json!({"asset_ids":ids}), true).is_err());
    }
    assert!(f
        .engine
        .tool(DUPES, json!({"mode":"hash","limit":201}), false)
        .is_err());
    assert_eq!(f.snapshot(), snap);
}

#[test]
fn duplicates_are_read_only_and_strict_at_fifty_ms() {
    let f = Fixture::new();
    let snap = f.snapshot();
    for (mode, count, skipped) in [
        ("hash", 2, 1),
        ("size_duration", 2, 0),
        ("name_pattern", 3, 0),
    ] {
        let out = f
            .engine
            .tool(DUPES, json!({"mode":mode,"root_id":f.root}), false)
            .unwrap();
        assert_eq!(out["total"], 1);
        assert_eq!(out["skipped_no_hash"], skipped);
        let assets = out["groups"][0]["assets"].as_array().unwrap();
        assert_eq!(assets.len(), count);
        assert!(assets.iter().any(|a| a["asset_id"] == f.ids[0]
            && a["relative_path"] == "sound/base.mp3"
            && a["size"] == 16
            && a["duration"] == 1.88));
        assert_eq!(
            f.call(DUPES, json!({"mode":mode,"offset":1}))["groups"],
            json!([])
        );
    }
    assert_eq!(f.snapshot(), snap);
}

#[path = "polish_b2_mcp_mutations.rs"]
mod mutations;
#[path = "note_versions_tests.rs"]
mod note_versions;
