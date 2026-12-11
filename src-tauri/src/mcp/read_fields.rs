// 职责：定义并应用 MCP 资产字段投影。
// 输入：外部请求的顶层字段名与已脱敏的结构化素材。
// 输出：完整或精简的 JSON 条目，始终保留素材标识。
use serde::Serialize;
use serde_json::Value;

use super::{encode, invalid_args};
use crate::models::IpcError;

pub(in crate::mcp) const SEARCH_FIELDS: &[&str] = &[
    "asset_id",
    "root_id",
    "relative_path",
    "file_name",
    "media_kind",
    "missing",
    "duration_ms",
    "width",
    "height",
    "frame_rate",
    "lufs",
    "tags",
    "rating",
    "has_note",
    "note_summary",
    "rights",
    "ai",
];

pub(in crate::mcp) const DETAIL_FIELDS: &[&str] = &[
    "asset_id",
    "root_id",
    "relative_path",
    "file_name",
    "media_kind",
    "rating",
    "tags",
    "has_note",
    "note_summary",
    "note_body",
    "specs",
    "ai",
    "rights",
];

pub(super) struct Fields(Option<Vec<String>>);

impl Fields {
    pub(super) fn new(fields: Option<Vec<String>>, allowed: &[&str]) -> Result<Self, IpcError> {
        if let Some(fields) = &fields {
            if fields.len() > allowed.len()
                || fields.iter().enumerate().any(|(index, field)| {
                    !allowed.contains(&field.as_str()) || fields[..index].contains(field)
                })
            {
                return Err(invalid_args());
            }
        }
        Ok(Self(fields))
    }

    pub(super) fn includes(&self, field: &str) -> bool {
        field == "asset_id"
            || self
                .0
                .as_ref()
                .is_none_or(|fields| fields.iter().any(|name| name == field))
    }

    pub(super) fn project(&self, items: Vec<impl Serialize>) -> Result<Vec<Value>, IpcError> {
        items
            .into_iter()
            .map(|item| {
                let mut value = encode(item)?;
                if let Some(fields) = value.as_object_mut() {
                    fields.retain(|name, _| self.includes(name));
                }
                Ok(value)
            })
            .collect()
    }
}
