// 职责：定义作用域 AI 搜索、命中理由及快捷筛选的 IPC 契约。
// 输入：库内卡片查询、显式搜索模式和可移除的扩写词。
// 输出：分页卡片、简短命中证据、降级状态和作用域计数。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{AssetCardPage, AssetCardQuery};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiSearchMode {
    #[default]
    Local,
    Semantic,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AiExpansion {
    pub categories: Vec<String>,
    pub moods: Vec<String>,
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, TS)]
pub struct AiSearchRequest {
    pub query: AssetCardQuery,
    pub mode: AiSearchMode,
    pub category: Option<String>,
    pub mood: Option<String>,
    pub expansion: Option<AiExpansion>,
}

#[derive(Debug, Serialize, TS)]
pub struct AiSearchHit {
    pub asset_id: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct AiSearchResult {
    pub page: AssetCardPage,
    pub reasons: Vec<AiSearchHit>,
    pub expansion: AiExpansion,
    pub degraded: bool,
}

#[derive(Debug, Serialize, TS)]
pub struct AiFacet {
    pub value: String,
    pub count: u32,
}

#[derive(Debug, Default, Serialize, TS)]
pub struct AiFacets {
    pub categories: Vec<AiFacet>,
    pub moods: Vec<AiFacet>,
}

pub(super) fn export(dir: &std::path::Path) -> Result<(), ts_rs::ExportError> {
    AiSearchRequest::export_all_to(dir)?;
    AiSearchResult::export_all_to(dir)?;
    AiFacets::export_all_to(dir)?;
    // AssetCardPage and AssetCardQuery retain the shared library binding conventions.
    for name in [
        "AiSearchRequest",
        "AiSearchMode",
        "AiSearchResult",
        "AiSearchHit",
        "AiExpansion",
        "AiFacet",
        "AiFacets",
    ] {
        let path = dir.join(format!("{name}.ts"));
        let generated = std::fs::read_to_string(&path)?;
        let header = concat!(
            "// 职责：定义本地 AI 搜索 IPC 数据。\n",
            "// 输入：Rust AI 搜索类型契约。\n",
            "// 输出：ts-rs 生成的 TypeScript 类型。\n"
        );
        std::fs::write(path, header.to_owned() + &generated)?;
    }
    Ok(())
}
