// 职责：汇总 MCP 可见的 AI 队列与近期持久化结果。
// 输入：本机队列状态、在线库范围和最近失败条数上限。
// 输出：队列计数、分类失败计数与不含提供方响应的失败摘要。
use std::{collections::BTreeMap, sync::Arc};

use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    ai::AiService,
    db::{AppDb, MediaRoot},
    models::IpcError,
};

pub(super) const FAILURE_LIMIT: u32 = 100;
const DEFAULT_FAILURE_LIMIT: u32 = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    recent_failures_limit: Option<u32>,
}

pub(super) fn status(
    db: &AppDb,
    ai: Option<&Arc<AiService>>,
    roots: &[MediaRoot],
    args: Value,
) -> Result<Value, IpcError> {
    let input: Input = serde_json::from_value(args).map_err(|_| bad_limit())?;
    let limit = input.recent_failures_limit.unwrap_or(DEFAULT_FAILURE_LIMIT);
    if limit > FAILURE_LIMIT {
        return Err(bad_limit());
    }
    let scope = serde_json::to_string(&roots.iter().map(|root| &root.root_id).collect::<Vec<_>>())
        .expect("root IDs are serializable");
    let live = ai.map(|ai| ai.mcp_queue_view());
    let pending = live.as_ref().map_or(0, |(_, count)| *count);
    let running = u32::from(
        live.as_ref()
            .is_some_and(|(q, _)| q.active_asset_id.is_some()),
    );
    let (succeeded, failed, unsupported, timeouts, payload_failed, failure_counts, items) = db.read(|conn| {
        // One SQLite snapshot keeps the grouped counts and recent items consistent.
        let tx = conn.unchecked_transaction()?;
        let mut failed = 0;
        let mut succeeded = 0;
        let mut unsupported = 0;
        let mut timeouts = 0;
        let mut payload_failed = 0;
        let mut failure_counts = BTreeMap::new();
        {
            let mut stmt = tx.prepare_cached(
                "SELECT a.status,a.error_code,count(*) FROM asset_ai a JOIN locations l USING(asset_id)
                 WHERE l.missing=0 AND l.root_id IN (SELECT value FROM json_each(?1))
                 GROUP BY a.status,a.error_code",
            )?;
            let groups = stmt.query_map([&scope], |row| Ok((
                row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, u64>(2)?
            )))?;
            for group in groups {
                let (status, code, count) = group?;
                match status.as_str() {
                    "ready" => succeeded += count,
                    "unsupported" => unsupported += count,
                    _ => failed += count,
                }
                if let Some(code) = code {
                    let code = safe_code(&code);
                    *failure_counts.entry(code.to_owned()).or_insert(0) += count;
                    match code {
                        "ai_http_timeout" | "ai_payload_timeout" => timeouts += count,
                        "ai_payload_failed" => payload_failed += count,
                        _ => (),
                    }
                }
            }
        }
        let items = {
            let mut stmt = tx.prepare_cached(
                "SELECT a.asset_id,a.status,a.error_code,a.updated_at FROM asset_ai a
                 JOIN locations l USING(asset_id) WHERE a.status<>'ready' AND l.missing=0
                 AND l.root_id IN (SELECT value FROM json_each(?1))
                 ORDER BY a.updated_at DESC,a.asset_id LIMIT ?2",
            )?;
            let items = stmt.query_map(params![scope, limit], |row| {
                let code: String = row.get(2)?;
                let code = safe_code(&code);
                Ok(json!({"asset_id":row.get::<_, String>(0)?,"status":row.get::<_, String>(1)?,
                    "error_code":code,"reason":reason(code),"updated_at":row.get::<_, i64>(3)?}))
            })?;
            items.collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.commit()?;
        Ok((succeeded, failed, unsupported, timeouts, payload_failed, failure_counts, items))
    })?;
    let queue = live.map(|(queue, _)| queue);
    Ok(
        json!({"queue_available":queue.is_some(),"phase":queue.as_ref().map(|q| &q.phase),
        "last_error_code":queue.as_ref().and_then(|q| q.last_error_code.as_deref()).map(safe_code),
        "counts":{"pending":pending,"running":running,"succeeded":succeeded,"failed":failed,
          "unsupported":unsupported,"timeouts":timeouts,"payload_failed":payload_failed},
        "failure_counts":failure_counts,"items":items}),
    )
}

fn bad_limit() -> IpcError {
    IpcError::new("invalid_args", "recent_failures_limit 须为 0–100 的整数。")
}

fn safe_code(code: &str) -> &str {
    if code.starts_with("ai_")
        && code.len() <= 64
        && code
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    {
        code
    } else {
        "ai_unknown_failure"
    }
}

fn reason(code: &str) -> &'static str {
    match code {
        "ai_http_timeout" => "AI 服务请求超时。",
        "ai_payload_timeout" => "本机媒体采样超时。",
        "ai_payload_failed" => "无法准备供分析的媒体样本。",
        "ai_payload_unsupported" => "素材类型或媒体格式不支持分析。",
        "ai_rate_limited" => "AI 提供方限流。",
        "ai_http_auth" => "AI 提供方未授权，请检查端点与密钥。",
        "ai_offline" => "无法访问素材原件，请检查挂载和文件位置。",
        "ai_http_failed" => "AI 服务请求失败，请检查服务配置与连接。",
        _ => "分析未完成，请按 error_code 排查。",
    }
}
