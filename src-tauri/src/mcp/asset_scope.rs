// 职责：区分 MCP 批量操作的素材缺失、库离线和未知 ID。
// 输入：在线挂载快照、索引连接和已验证素材 ID。
// 输出：可由代理处理的拒绝或跳过原因。
use rusqlite::{Connection, OptionalExtension};

use crate::models::IpcError;

pub(super) fn excluded(
    conn: &Connection,
    id: &str,
    online: &[String],
) -> Result<Option<&'static str>, IpcError> {
    let location: Option<(String, bool)> = conn
        .prepare_cached("SELECT root_id,missing FROM locations WHERE asset_id=?1")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    Ok(match location {
        None => Some("asset_not_found"),
        Some((root, _)) if !online.contains(&root) => Some("root_offline"),
        Some((_, true)) => Some("asset_missing"),
        Some(_) => None,
    })
}

pub(super) fn unavailable(id: &str, reason: &'static str) -> IpcError {
    let action = match reason {
        "asset_missing" => "索引标记原文件缺失。请恢复文件并重新扫描，或使用 skip_offline 跳过。",
        "root_offline" => "所在素材库当前不可访问。请重新挂载，或使用 skip_offline 跳过。",
        _ => "素材 ID 不存在。请重新查询素材库以获取当前 ID。",
    };
    IpcError::new(reason, format!("素材 {id}：{action}"))
}
