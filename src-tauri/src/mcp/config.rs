// 职责：持久化独立 MCP 开关，不持有或序列化任何令牌。
// 输入：应用私有目录、端口与二级写权限。
// 输出：默认关闭的配置、原子 JSON 与通用错误。
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::store;
use crate::models::{IpcError, McpConfig};

const FILE: &str = "mcp_config.json";
const MAX: usize = 16 * 1024;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub config: McpConfig,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Settings {
    pub(super) fn load(data: &Path) -> Result<Self, IpcError> {
        let Some(bytes) = store::read(data, FILE, MAX)? else {
            return Ok(Self::default());
        };
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }

    pub(super) fn save(&self, data: &Path) -> Result<(), IpcError> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| invalid())?;
        if bytes.len() > MAX {
            return Err(invalid());
        }
        store::write(data, FILE, &bytes)
    }
}

pub(crate) fn validate_port(port: u16, isolated: bool) -> Result<(), IpcError> {
    if port >= 1024 || (port == 0 && isolated) {
        return Ok(());
    }
    Err(IpcError::new(
        "mcp_invalid_port",
        "端口必须在 1024 至 65535 之间。",
    ))
}

fn invalid() -> IpcError {
    IpcError::new(
        "mcp_config_invalid",
        "本机 MCP 配置不可用，请在设置中重新保存。",
    )
}
