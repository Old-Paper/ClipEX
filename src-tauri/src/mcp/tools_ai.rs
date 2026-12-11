// 职责：校验 MCP 素材分析批次，仅委托已有 AI 队列。
// 输入：授权调用、素材 UUID、启用的 AI 服务和干运行开关。
// 输出：排队和跳过计数，不直接发网络请求或写撤销日志。
use std::{collections::HashSet, sync::Arc};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    ai::{mcp_queue::not_configured, AiService},
    db::{AppDb, MediaRoot},
    identity::validate_uuid,
    models::IpcError,
};

use super::{asset_scope, engine::invalid_args};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    asset_ids: Vec<String>,
    #[serde(default)]
    force_reanalyze: bool,
    #[serde(default)]
    skip_offline: bool,
}

pub(super) fn enqueue(
    db: &AppDb,
    ai: Option<&Arc<AiService>>,
    args: Value,
    roots: &[MediaRoot],
    dry: bool,
) -> Result<Value, IpcError> {
    let input: Input = serde_json::from_value(args).map_err(|_| invalid_args())?;
    if !(1..=200).contains(&input.asset_ids.len()) {
        return Err(IpcError::new("invalid_batch", "单批须为 1 至 200 项素材。"));
    }
    let mut seen = HashSet::new();
    for id in &input.asset_ids {
        validate_uuid(id)?;
        if !seen.insert(id) {
            return Err(invalid_args());
        }
    }
    let online = roots
        .iter()
        .map(|root| root.root_id.clone())
        .collect::<Vec<_>>();
    let mut ids = Vec::new();
    let mut skipped = Vec::new();
    for id in input.asset_ids {
        let reason = db.read(|conn| Ok(asset_scope::excluded(conn, &id, &online)))??;
        if let Some(reason) = reason {
            if input.skip_offline && matches!(reason, "asset_missing" | "root_offline") {
                skipped.push(json!({"asset_id":id,"reason":reason}));
                continue;
            }
            return Err(asset_scope::unavailable(&id, reason));
        }
        ids.push(id);
    }
    let (queued, queue_skipped) = if ids.is_empty() {
        (0, 0)
    } else {
        ai.ok_or_else(not_configured)?
            .enqueue_selected(ids, roots, input.force_reanalyze, dry)?
    };
    Ok(
        json!({"dry_run":dry,"batch_id":null,"affected_count":queued,"queued":queued,
        "skipped":queue_skipped + skipped.len(),"skipped_assets":skipped}),
    )
}
