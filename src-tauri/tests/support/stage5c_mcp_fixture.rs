// 职责：隔离挂载目录、SQLite、MCP 配置与回环客户端。
// 输入：合成 MP3 素材、版权和标签元数据，以及 JSON-RPC 请求。
// 输出：可核对磁盘和数据库状态的专项测试夹具。
use clipex_lib::{
    db::AppDb,
    mcp::McpService,
    models::{LicenseStatus, SaveAssetRightsRequest},
};
use std::{fs, path::PathBuf, sync::Arc};
use uuid::Uuid;

#[path = "stage5c_mcp_support.rs"]
pub(crate) mod support;
pub use support::client::{request, Client};
pub use support::seed;

pub const SOURCE: &str = "未分类/scary.mp3";
pub const SECOND: &str = "未分类/creepy.mp3";
pub const DEST: &str = "音效/恐怖";
pub const MOVED: &str = "音效/恐怖/scary.mp3";
pub const RENAMED: &str = "音效/恐怖/恐怖音效.mp3";
pub const CERT: &str = "SYNTHETIC_CERT_ONLY\r\n授权 ✓\r\n";
pub const NOTE: &str = "手写备注";
pub const ORIGINAL: &[u8] = b"ID3\x03\0\0\0\0\0\x04test";

pub struct Fixture {
    pub service: McpService,
    pub db: Arc<AppDb>,
    pub data_dir: PathBuf,
    pub library: PathBuf,
    pub root_id: String,
    pub first: String,
    pub second: String,
    pub third: String,
    _temp: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().join("private-data");
        let db = Arc::new(AppDb::open(&data_dir.join("library.db")).unwrap());
        let device = Uuid::new_v4().to_string();
        let library = temp.path().join("SyntheticLibrary");
        fs::create_dir(&library).unwrap();
        let root_id = db.add_root(&library, &data_dir).unwrap().root_id;
        let first = seed(&db, &library, &root_id, &device, SOURCE, ORIGINAL);
        let second = seed(&db, &library, &root_id, &device, SECOND, b"ID3-creepy");
        let third = seed(
            &db,
            &library,
            &root_id,
            &device,
            "音乐/thriller.mp3",
            b"ID3-thriller",
        );
        db.set_asset_tags(
            &first,
            vec!["scary".into(), "creepy".into(), "恐怖".into()],
            &device,
        )
        .unwrap();
        db.set_asset_tags(&second, vec!["creepy".into(), "thriller".into()], &device)
            .unwrap();
        db.set_asset_tags(&third, vec!["thriller".into()], &device)
            .unwrap();
        db.upsert_note(&first, NOTE.into(), None, &device).unwrap();
        db.set_asset_rating(vec![first.clone()], 2, &device)
            .unwrap();
        db.save_asset_rights(
            SaveAssetRightsRequest {
                asset_id: first.clone(),
                license_status: LicenseStatus::RoyaltyFree,
                source_platform: "Pixabay".into(),
                author_name: "合成作者".into(),
                source_url: "https://pixabay.com/music/example-1234/".into(),
                source_asset_id: "1234".into(),
                license_label: "Pixabay Content License".into(),
                downloaded_at: Some(1_770_000_000_000),
                certificate_text: Some(CERT.into()),
            },
            &device,
        )
        .unwrap();
        let with_ai = second.clone();
        db.writer().execute(move |conn| {
            conn.execute(
                "INSERT INTO asset_ai(asset_id,status,asset_category,summary,moods_json,keywords_json,
                 media_traits,provider_kind,model_id,source_fingerprint,analyzed_at,updated_at)
                 VALUES(?1,'ready','音效SFX','逼近的脚步','[\"悬疑\"]','[\"脚步\"]','合成',
                 'local','fixture','fixture',1,1)",
                [&with_ai],
            )
        }).unwrap();
        let service = McpService::new(db.clone(), data_dir.clone());
        Self {
            service,
            db,
            data_dir,
            library,
            root_id,
            first,
            second,
            third,
            _temp: temp,
        }
    }

    pub fn client(&self, allow_writes: bool) -> Client {
        support::client(&self.service, allow_writes)
    }

    pub fn assert_token_not_persisted(&self, auth: &str) {
        let token = auth.strip_prefix("Bearer ").unwrap();
        let private = self.data_dir.join("mcp-private");
        assert!(private.join("mcp_config.json").is_file());
        assert!(private.join("mcp_token.dpapi").is_file());
        for dir in [&self.data_dir, &private] {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    let content = fs::read(&path).unwrap();
                    assert!(
                        !content
                            .windows(token.len())
                            .any(|part| part == token.as_bytes()),
                        "bearer token in persisted {}",
                        path.display()
                    );
                }
            }
        }
    }
}
