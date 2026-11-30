// 职责：验证同设备恢复、提交标记顺序与完整性闸门。
// 输入：隔离 SQLite 源/目标库与纯内存远端。
// 输出：无需外部服务的快照发布和恢复断言。
use super::*;
use crate::{
    db::AppDb,
    guard::Guard,
    models::AppSettings,
    sync::{ProviderError, RemoteObject},
};
use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, Mutex, RwLock},
};

#[derive(Default)]
struct Remote(Mutex<Vec<(String, Vec<u8>)>>);

impl StorageProvider for Remote {
    fn name(&self) -> &'static str {
        "memory"
    }
    fn list_objects(&self, _: &str, _: &CancelToken) -> Result<Vec<RemoteObject>, ProviderError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|(key, bytes)| object(key, bytes))
            .collect())
    }
    fn read_object(
        &self,
        key: &str,
        _: &CancelToken,
    ) -> Result<Box<dyn Read + Send>, ProviderError> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, bytes)| Box::new(Cursor::new(bytes.clone())) as Box<dyn Read + Send>)
            .ok_or(ProviderError::Integrity)
    }
    fn upload_object(
        &self,
        local: &Path,
        key: &str,
        _: &CancelToken,
    ) -> Result<RemoteObject, ProviderError> {
        let bytes = fs::read(local)?;
        let item = object(key, &bytes);
        self.0.lock().unwrap().push((key.into(), bytes));
        Ok(item)
    }
    fn cancel(&self) {}
}

fn object(key: &str, bytes: &[u8]) -> RemoteObject {
    RemoteObject {
        key: key.into(),
        size_bytes: bytes.len() as u64,
        modified_ms: None,
    }
}

fn engine(dir: &Path, device: &str) -> SyncEngine {
    let settings = AppSettings::default();
    SyncEngine::new(
        Arc::new(AppDb::open(&dir.join("library.db")).unwrap()),
        Arc::new(RwLock::new(settings.clone())),
        Arc::new(Guard::new(settings)),
        dir.to_owned(),
        None,
        device.into(),
    )
}

fn count(engine: &SyncEngine) -> i64 {
    engine
        .db
        .read(|c| Ok(c.query_row("SELECT count(*) FROM assets", [], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn same_device_restore_requires_committed_and_intact_snapshot() {
    let device = Uuid::new_v4().to_string();
    let library = Uuid::new_v4().to_string();
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let source = engine(source.path(), &device);
    let target = engine(target.path(), &device);
    source.db.writer().execute(move |conn| {
        conn.execute(
            "INSERT INTO assets(asset_id, size_bytes, fingerprint, rating, updated_at, device_id) VALUES (?1, 1, ?2, 3, 1, ?3)",
            rusqlite::params![Uuid::new_v4().to_string(), format!("fp1:{}", "a".repeat(64)), device],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(count(&source), 1);
    let token = CancelToken::new();
    let remote = Remote::default();
    fs::create_dir(&source.private).unwrap();
    Snapshot::export(&source, &library, &Default::default())
        .unwrap()
        .upload(&remote, &token)
        .unwrap();
    let marker = {
        let mut objects = remote.0.lock().unwrap();
        assert_eq!(objects.len(), 2);
        assert!(objects[0].0.ends_with(".json"));
        let marker = objects.pop().unwrap();
        assert!(marker.0.ends_with(".commit"));
        marker
    };
    assert!(!download(&target, &remote, &library, &Default::default(), &token).unwrap());
    assert_eq!(count(&target), 0);
    remote.0.lock().unwrap().push(marker);
    let original = {
        let mut objects = remote.0.lock().unwrap();
        let original = objects[0].1[0];
        objects[0].1[0] ^= 1;
        original
    };
    assert_eq!(
        download(&target, &remote, &library, &Default::default(), &token)
            .unwrap_err()
            .code,
        "snapshot_integrity"
    );
    assert_eq!(count(&target), 0);
    remote.0.lock().unwrap()[0].1[0] = original;
    download(&target, &remote, &library, &Default::default(), &token).unwrap();
    assert_eq!(count(&target), 1);
}

#[test]
fn snapshot_error_details_only_expose_static_categories() {
    use merge::MergeError;
    use MetadataOperation::{Apply, Export};

    let cases = [
        (
            MergeError::Invalid("private-fixture"),
            Export,
            "snapshot_export_data_invalid",
        ),
        (
            MergeError::Invalid("private-fixture"),
            Apply,
            "snapshot_apply_data_invalid",
        ),
        (
            MergeError::Io(std::io::Error::other("private-fixture")),
            Export,
            "snapshot_local_io",
        ),
        (
            MergeError::Sqlite(rusqlite::Error::InvalidColumnName("private-fixture".into())),
            Export,
            "snapshot_database_read_failed",
        ),
        (
            MergeError::Sqlite(rusqlite::Error::InvalidColumnName("private-fixture".into())),
            Apply,
            "snapshot_database_apply_failed",
        ),
        (
            MergeError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some("private-fixture".into()),
            )),
            Export,
            "snapshot_database_busy",
        ),
        (MergeError::SizeLimit, Export, "snapshot_size_limit"),
        (MergeError::RecordLimit, Apply, "snapshot_record_limit"),
    ];
    for (error, operation, code) in cases {
        let result = metadata_error(error, operation);
        assert_eq!(result.code, code);
        assert!(!serde_json::to_string(&result)
            .unwrap()
            .contains("private-fixture"));
    }
}
