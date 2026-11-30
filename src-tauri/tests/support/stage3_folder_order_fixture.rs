// 职责：为目录排序同步测试构建互相隔离的应用、媒体树和本地 Rclone 远端。
// 输入：部署的 Windows Rclone 侧车和合成的 v1 排序数据。
// 输出：生产备份、恢复、挂载及增量合并的离线测试夹具。
use std::{
    fs,
    path::{Path, PathBuf},
};

use clipex_lib::{
    cancel::CancelToken,
    folders::{list_folders, mount_root},
    models::SyncAction,
    state::AppState,
    sync::rclone::RcloneStorageProvider,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const LIBRARY: &str = "21111111-1111-4111-8111-111111111111";
pub const ALPHA: &str = "22222222-2222-4222-8222-222222222222";
pub const BRAVO: &str = "32222222-2222-4222-8222-222222222222";
pub const CHARLIE: &str = "42222222-2222-4222-8222-222222222222";
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}
pub const MIRROR: &str = "测试 素材库";
pub const NESTED: &str = "alpha";

pub fn device(path: &Path, id: &str) -> AppState {
    fs::create_dir_all(path).unwrap();
    fs::write(path.join("device_id"), id).unwrap();
    let state = AppState::open(path.to_owned(), None).unwrap();
    state.settings.write().unwrap().sync.library_id = Some(LIBRARY.into());
    state
}

pub fn create_media(root: &Path) {
    for relative in ["alpha/first", "alpha/second", "bravo"] {
        fs::create_dir_all(root.join(relative)).unwrap();
    }
    fs::write(root.join("bravo/sample.png"), b"synthetic media bytes").unwrap();
}

pub fn order_path(state: &AppState) -> PathBuf {
    state.data_dir.join("folder_order.json")
}

pub fn children(state: &AppState, root_id: &str, parent: &str) -> Vec<String> {
    list_folders(state, Some(root_id.into()))
        .unwrap()
        .into_iter()
        .filter(|node| node.parent_rel_dir.as_deref().unwrap_or("") == parent)
        .map(|node| node.name)
        .collect()
}

pub fn envelope(device: &str, snapshot: &str) -> Value {
    json!({"schema_version":1,"library_id":LIBRARY,"device_id":device,
        "snapshot_id":snapshot,"records":[]})
}

pub fn group(parent: &str, clock: i64, device: &str, entries: &[(&str, f64)]) -> Value {
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, seq)| json!({"name":name,"seq":seq}))
        .collect();
    json!({"mirror_dir_name":MIRROR,"parent_rel_path":parent,"entries":entries,
        "updated_at":clock,"device_id":device})
}

fn rclone_exe() -> PathBuf {
    if let Some(exe) = std::env::var_os("CLIPEX_TEST_RCLONE") {
        let exe = PathBuf::from(exe);
        assert!(
            exe.is_absolute() && exe.is_file(),
            "CLIPEX_TEST_RCLONE must be an absolute path to the Rclone executable"
        );
        return exe;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    ["target/release/sidecar/rclone.exe", "sidecar/rclone.exe"]
        .iter()
        .map(|rel| manifest.join(rel))
        .find(|path| path.is_file())
        .expect("Deploy the Windows Rclone sidecar or set CLIPEX_TEST_RCLONE to its absolute path")
}

pub struct Pair {
    pub a: AppState,
    pub b: AppState,
    pub a_root: String,
    pub restored: PathBuf,
    pub remote: PathBuf,
    a_provider: RcloneStorageProvider,
    b_provider: RcloneStorageProvider,
    cancel: CancelToken,
    _temp: tempfile::TempDir,
}

impl Pair {
    pub fn new() -> Self {
        let temp = tempfile::Builder::new()
            .prefix("ClipEX 排序 ")
            .tempdir()
            .unwrap();
        let base = temp.path();
        let remote = base.join("伪远端");
        let source = base.join("private-source-parent").join(MIRROR);
        let restore = base.join("private-restore-parent");
        fs::create_dir(&remote).unwrap();
        fs::create_dir(&restore).unwrap();
        create_media(&source);

        let a = device(&base.join("private-A"), ALPHA);
        let b = device(&base.join("private-B"), BRAVO);
        let a_root = mount_root(&a, &source).unwrap().root_id;
        a.settings.write().unwrap().sync.backup_root_ids = vec![a_root.clone()];
        b.settings.write().unwrap().sync.restore_dir = Some(restore.to_str().unwrap().into());
        let exe = rclone_exe();
        let provider = |state: &AppState| {
            let private = state.data_dir.join("sync");
            fs::create_dir(&private).unwrap();
            RcloneStorageProvider::local_alias(&exe, &private, &remote).unwrap()
        };
        let a_provider = provider(&a);
        let b_provider = provider(&b);
        Self {
            a,
            b,
            a_root,
            restored: restore.join(MIRROR),
            remote,
            a_provider,
            b_provider,
            cancel: CancelToken::new(),
            _temp: temp,
        }
    }

    pub fn seed_a(&self, roots: Value) {
        fs::write(
            order_path(&self.a),
            serde_json::to_vec(&json!({"version":1,"roots":roots})).unwrap(),
        )
        .unwrap();
    }

    pub fn backup(&self) {
        self.a
            .sync
            .run_with_provider(SyncAction::Backup, &self.a_provider, &self.cancel)
            .unwrap();
    }

    pub fn restore(&self) {
        self.b
            .sync
            .run_with_provider(SyncAction::Restore, &self.b_provider, &self.cancel)
            .unwrap();
    }

    pub fn mount_restored(&self) -> String {
        let root = mount_root(&self.b, &self.restored).unwrap().root_id;
        assert_ne!(root, self.a_root);
        root
    }

    pub fn pull(&self) {
        self.b
            .sync
            .pull_metadata_with_provider(&self.b_provider, &self.cancel)
            .unwrap();
    }

    fn metadata(&self, device: &str) -> PathBuf {
        self.remote
            .join("_ClipEX_Meta")
            .join(LIBRARY)
            .join("metadata")
            .join(device)
    }

    pub fn backup_snapshot(&self) -> String {
        let mut snapshots = fs::read_dir(self.metadata(ALPHA))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"));
        let path = snapshots.next().expect("backup snapshot");
        assert!(snapshots.next().is_none());
        assert!(path.with_extension("commit").is_file());
        fs::read_to_string(path).unwrap()
    }

    pub fn commit(&self, device: &str, groups: Vec<Value>) {
        self.commit_raw(device, |mut snapshot| {
            snapshot["folder_orders"] = json!(groups);
            snapshot.to_string()
        });
    }

    pub fn commit_raw(&self, device: &str, snapshot: impl FnOnce(Value) -> String) {
        let id = Uuid::new_v4().to_string();
        let bytes = snapshot(envelope(device, &id)).into_bytes();
        let marker = json!({"snapshot_id":id,"size_bytes":bytes.len(),
            "sha256":format!("{:x}", Sha256::digest(&bytes))});
        let directory = self.metadata(device);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(format!("{id}.json")), bytes).unwrap();
        fs::write(
            directory.join(format!("{id}.commit")),
            serde_json::to_vec(&marker).unwrap(),
        )
        .unwrap();
    }
}
