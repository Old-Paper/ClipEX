// 职责：定义 MCP 主窗口 IPC 的最小共享契约。
// 输入：服务开关、监听端口、写权限与本地批次流。
// 输出：脱敏状态、批次摘要及显式请求的一次性客户端配置。
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

pub const DEFAULT_MCP_PORT: u16 = 39173;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct McpConfig {
    pub enabled: bool,
    pub port: u16,
    pub allow_writes: bool,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_MCP_PORT,
            allow_writes: false,
        }
    }
}

#[derive(Serialize, TS)]
pub struct McpStatus {
    pub config: McpConfig,
    pub listening_port: Option<u16>,
    pub has_token: bool,
    pub token_suffix: Option<String>,
    pub startup_error: Option<String>,
}

#[derive(Serialize, TS)]
pub struct McpClientConfig {
    pub client_config: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
pub struct McpBatchSummary {
    pub batch_id: String,
    pub summary: String,
    pub affected_count: u32,
    pub undone: bool,
    #[serde(default)]
    pub root_ids: Vec<String>,
}

pub(super) fn export(out: &Path) -> Result<(), ts_rs::ExportError> {
    McpStatus::export_all_to(out)?;
    McpClientConfig::export_all_to(out)?;
    McpBatchSummary::export_all_to(out)?;
    for (name, purpose) in [
        ("McpConfig", "配置本机监听与写权限。"),
        ("McpStatus", "返回本机服务与脱敏令牌状态。"),
        ("McpClientConfig", "一次性返回用户主动请求的复制内容。"),
        ("McpBatchSummary", "显示近期整理与撤销状态。"),
    ] {
        let path = out.join(format!("{name}.ts"));
        let text = std::fs::read_to_string(&path)?;
        std::fs::write(path, format!("// 职责：{purpose}\n// 输入：Rust MCP IPC 契约。\n// 输出：ts-rs 生成类型。\n{text}"))?;
    }
    Ok(())
}
