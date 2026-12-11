// 职责：构造仅使用本地临时空间的双轨测试夹具。
// 输入：既有合成素材与真实公开回环服务。
// 输出：独立轨道、无外联的 AI 队列与工具名称。
mod registry;
mod snapshot;
mod track_a;
mod track_b;

pub(crate) use registry::Registry;
pub(crate) use track_a::run as track_a;
pub(crate) use track_b::run as track_b;

use crate::fixture::{self, Client, Fixture};
use clipex_lib::{
    ai::AiService,
    mcp::McpService,
    models::{AiConfigUpdate, AiProviderKind},
};
use std::sync::Arc;

const TAG: &str = "clipex_batch_tag_assets";
const UPDATE: &str = "clipex_batch_update_assets";
const MOVE: &str = "clipex_batch_move_assets";
const MERGE: &str = "clipex_merge_or_rename_tags";
const RIGHTS: &str = "clipex_batch_fill_rights";
const FOLDERS: &str = "clipex_manage_folders";
const AI: &str = "clipex_enqueue_ai_analyze";
const AI_STATUS: &str = "clipex_ai_queue_status";
const DELETE: &str = "clipex_delete_assets";
const UNDO: &str = "clipex_undo_batch";
const RECENT: &str = "clipex_list_recent_batches";

struct Case {
    service: McpService,
    ai: Arc<AiService>,
    f: Fixture,
    bare: String,
}

impl Case {
    fn new() -> Self {
        let f = Fixture::new();
        let bare = fixture::seed(
            &f.db,
            &f.library,
            &f.root_id,
            &uuid::Uuid::new_v4().to_string(),
            "bare/matrix.mp3",
            b"ID3-bare",
        );
        let ai = Arc::new(AiService::new(
            f.db.clone(),
            f.data_dir.clone(),
            None,
            || true,
        ));
        let service = McpService::standalone(f.db.clone(), f.data_dir.clone(), Some(ai.clone()));
        Self {
            service,
            ai,
            f,
            bare,
        }
    }

    fn configure_ai(&self) {
        self.ai
            .save_config(AiConfigUpdate {
                enabled: true,
                provider_kind: AiProviderKind::Local,
                base_url: "http://127.0.0.1:9".into(),
                model_id: "matrix-fixture".into(),
                api_key: Some(registry::MOCK_KEY.into()),
                ..Default::default()
            })
            .unwrap();
    }

    fn connect(&self, registry: &mut Registry, writes: bool) -> Client {
        let c = fixture::support::client(&self.service, writes);
        registry.connect(&c, &self.f.library, &self.f.data_dir);
        c
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = self.ai.control(clipex_lib::models::AiQueueAction::Cancel);
    }
}
