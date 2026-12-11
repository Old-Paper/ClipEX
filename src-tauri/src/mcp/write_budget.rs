// 职责：限制单个本机 MCP 服务的持续写入速率。
// 输入：真实工具调用和单调时钟。
// 输出：允许一次写操作或返回下一令牌的等待时间。
use std::time::{Duration, Instant};

use serde_json::json;

use super::tool_error::ToolError;
use crate::models::IpcError;

const BURST: u32 = 24;
const REFILL: Duration = Duration::from_secs(1);

pub(super) struct WriteBudget {
    available: Duration,
    updated_at: Instant,
}

impl Default for WriteBudget {
    fn default() -> Self {
        Self {
            available: REFILL * BURST,
            updated_at: Instant::now(),
        }
    }
}

impl WriteBudget {
    pub(super) fn take(&mut self) -> Result<(), ToolError> {
        let now = Instant::now();
        self.available = (self.available + now.duration_since(self.updated_at)).min(REFILL * BURST);
        self.updated_at = now;
        if let Some(remaining) = self.available.checked_sub(REFILL) {
            self.available = remaining;
            return Ok(());
        }
        let retry_after_ms = (REFILL - self.available).as_nanos().div_ceil(1_000_000) as u64;
        Err(ToolError::with_details(
            IpcError::new(
                "rate_limited",
                "MCP 写入调用过于频繁，请等待 retry_after_ms 毫秒后重试。",
            ),
            json!({"retry_after_ms":retry_after_ms}),
        ))
    }
}
