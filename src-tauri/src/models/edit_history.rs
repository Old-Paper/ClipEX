// 职责：定义用户素材编辑的事务输入与精确回执。
// 输入：标签增删、目标星级或历史中的前后值。
// 输出：serde IPC 契约与 ts-rs 前端类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum AssetEdit {
    Rating {
        rating: u8,
    },
    Tags {
        add: Vec<String>,
        remove: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "field", content = "value", rename_all = "snake_case")]
pub enum AssetEditValue {
    Rating(u8),
    Tags(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AssetEditReceipt {
    pub asset_id: String,
    pub before: AssetEditValue,
    pub after: AssetEditValue,
}
