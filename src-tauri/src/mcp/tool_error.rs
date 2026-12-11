// 职责：携带 MCP 工具错误及经过部署边界审核的详情。
// 输入：领域错误和工具明确提供的 JSON 对象。
// 输出：保留原错误码及安全详情的协议层错误。
use serde_json::{Map, Value};

use crate::models::IpcError;

#[derive(Debug)]
pub(super) struct ToolError {
    pub(super) base: IpcError,
    pub(super) details: Map<String, Value>,
}

impl ToolError {
    pub(super) fn with_details(error: IpcError, details: Value) -> Self {
        Self {
            base: error,
            details: details
                .as_object()
                .expect("tool error details object")
                .clone(),
        }
    }
}

impl From<IpcError> for ToolError {
    fn from(base: IpcError) -> Self {
        Self {
            base,
            details: Map::new(),
        }
    }
}

impl From<crate::db::DbError> for ToolError {
    fn from(error: crate::db::DbError) -> Self {
        IpcError::from(error).into()
    }
}

impl From<rusqlite::Error> for ToolError {
    fn from(error: rusqlite::Error) -> Self {
        IpcError::from(error).into()
    }
}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        IpcError::from(error).into()
    }
}
