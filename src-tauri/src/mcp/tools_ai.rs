// 职责：校验 MCP 素材分析批次，仅委托已有 AI 队列。
// 输入：授权调用、素材 UUID、启用的 AI 服务和干运行开关。
// 输出：排队和跳过计数，不直接发网络请求或写撤销日志。
use std::{collections::HashSet, sync::Arc};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    ai::{mcp_queue::not_configured, AiService},
    db::MediaRoot,
    identity::validate_uuid,
    models::IpcError,
};

use super::engine::invalid_args;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    asset_ids: Vec<String>,
    #[serde(default)]
    force_reanalyze: bool,
}

pub(super) fn enqueue(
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
    let (queued, skipped) = ai.ok_or_else(not_configured)?.enqueue_selected(
        input.asset_ids,
        roots,
        input.force_reanalyze,
        dry,
    )?;
    Ok(json!({"dry_run":dry,"queued":queued,"skipped":skipped}))
}
