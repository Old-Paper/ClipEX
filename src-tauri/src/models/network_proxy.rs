// 职责：声明应用级代理设置，保留未知的扩展字段。
// 输入：应用配置 JSON 或已授权设置窗口提交的全局代理设置。
// 输出：供各联网入口共享并由 ts-rs 导出的代理配置。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ExtraJson, ProxyMode};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct NetworkProxyConfig {
    pub mode: ProxyMode,
    pub manual_url: Option<String>,
    #[serde(flatten)]
    #[ts(skip)]
    pub extra: ExtraJson,
}
