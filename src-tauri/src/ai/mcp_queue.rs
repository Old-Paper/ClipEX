// 职责：将 MCP 显式选择的素材以普通批量优先级加入 AI 队列。
// 输入：已通过写授权的有界素材 ID、在线挂载和预览标志。
// 输出：准确的排队/跳过计数，不同步访问 AI 网络接口。
use std::sync::Arc;

use crate::{
    db::MediaRoot,
    models::{AiStatus, IpcError},
};

use super::AiService;

impl AiService {
    pub(crate) fn mcp_queue_view(&self) -> (crate::models::AiQueueView, u32) {
        self.queue.lock().unwrap().mcp_view((self.editor_active)())
    }

    pub(crate) fn enqueue_selected(
        self: &Arc<Self>,
        ids: Vec<String>,
        roots: &[MediaRoot],
        force: bool,
        dry: bool,
    ) -> Result<(usize, usize), IpcError> {
        let settings = self.settings.lock().unwrap();
        self.connection(&settings).map_err(|_| not_configured())?;
        let requested = ids.len();
        let mut candidates = Vec::new();
        for id in ids {
            let location = self.db.ai_location(&id, None)?;
            let root = location.root.root_id;
            if !roots.iter().any(|entry| entry.root_id == root) {
                return Err(IpcError::new(
                    "mcp_ai_scope",
                    "只能排队分析在线挂载的素材。",
                ));
            }
            if !force
                && self
                    .db
                    .ai_read(&id, Some(&root))?
                    .is_some_and(|r| matches!(r.status, AiStatus::Ready))
            {
                continue;
            }
            candidates.push((id, root));
        }
        let count = self
            .queue
            .lock()
            .unwrap()
            .enqueue_selected(candidates, dry)?;
        if !dry && count > 0 {
            self.kick();
        }
        Ok((count, requested - count))
    }
}

pub(crate) fn not_configured() -> IpcError {
    IpcError::new(
        "mcp_ai_not_configured",
        "请先在 ClipEX 设置中启用并配置 AI 识图听音。",
    )
}
