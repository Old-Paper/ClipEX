// 职责：共享阶段 1 集成测试的临时素材库夹具。
// 输入：模拟挂载目录与独立 SQLite 路径。
// 输出：可重复调用的扫描与卡片查询辅助方法。
use clipex_lib::{
    cancel::CancelToken,
    media::scan_root,
    models::{AssetCardPage, AssetCardQuery, AssetCardView, MediaType, ScanSummary},
    state::AppState,
};
use std::{fs, path::PathBuf};

pub struct Library {
    pub state: AppState,
    pub root: PathBuf,
    pub root_id: String,
    _temp: tempfile::TempDir,
}

impl Library {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("media");
        fs::create_dir(&root).unwrap();
        let state = AppState::open(base.join("app"), None).unwrap();
        let mount = state.db.add_root(&root, &state.data_dir).unwrap();
        assert_eq!(state.db.list_roots().unwrap(), [mount.clone()]);
        Self {
            state,
            root,
            root_id: mount.root_id,
            _temp: temp,
        }
    }

    pub fn scan(&self, force: bool) -> ScanSummary {
        let result = scan_root(&self.state, &self.root_id, force, &CancelToken::new()).unwrap();
        assert!(result.complete, "{result:?}");
        assert_eq!(result.deferred, 0, "{result:?}");
        result
    }

    pub fn page(
        &self,
        root_id: Option<&str>,
        media_type: Option<MediaType>,
        offset: u32,
        limit: u32,
    ) -> AssetCardPage {
        self.state
            .db
            .list_asset_cards(AssetCardQuery {
                root_id: root_id.map(str::to_owned),
                media_type,
                folder_rel_path: None,
                include_subfolders: None,
                offset,
                limit,
                ..Default::default()
            })
            .unwrap()
    }

    pub fn card(&self, name: &str) -> AssetCardView {
        self.page(Some(&self.root_id), None, 0, 20)
            .items
            .into_iter()
            .find(|card| card.file_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing online card: {name}"))
    }
}
