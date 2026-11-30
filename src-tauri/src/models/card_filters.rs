// 职责：声明卡片排序键和轻量筛选枚举。
// 输入：素材分页 IPC 查询的 serde 数据。
// 输出：由 ts-rs 导出的单一前后端契约。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AssetSortField {
    #[default]
    ImportedAt,
    CreatedAt,
    ModifiedAt,
    Name,
    Kind,
    RightsStatus,
    Size,
    Rating,
    Duration,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AssetSortDir {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CardMediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CardRightsFilter {
    PixabayCertified,
    FreeCommercial,
    AttributionCommercial,
    PaidCommercial,
    NonCommercial,
    Unverified,
    MissingCertificate,
    Unfilled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ImportedWithin {
    Today,
    Last7d,
    Last30d,
}
