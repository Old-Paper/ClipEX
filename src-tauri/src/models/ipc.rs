// 职责：声明素材 IPC 的请求、返回值与具名错误。
// 输入：本地索引、媒体探测与分页查询的契约。
// 输出：由 serde 序列化、ts-rs 导出的共享类型。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{
    AssetCardView, AssetSortDir, AssetSortField, CardMediaKind, CardRightsFilter, ImportedWithin,
    LabColor, MediaType, MemoryTier,
};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GuardStatus {
    pub tree_rss_mb: u32,
    pub effective_limit_mb: Option<u32>,
    pub memory_tier: MemoryTier,
    pub memory_shedding: bool,
    #[ts(type = "number")]
    pub shed_epoch: u64,
    pub editor_active: bool,
    pub active_editor_name: Option<String>,
    pub cpu_percent: f32,
    #[ts(type = "number")]
    pub idle_secs: u64,
    pub idle_ready: bool,
    pub background_paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, thiserror::Error)]
#[error("{code}: {message}")]
pub struct IpcError {
    pub code: String,
    pub message: String,
}

impl IpcError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RootInfo {
    pub root_id: String,
    pub display_path: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ScanSummary {
    pub files_seen: u32,
    pub files_hashed: u32,
    pub unchanged: u32,
    pub indexed: u32,
    pub rebound: u32,
    pub marked_missing: u32,
    /// 按屏蔽规则清除的历史索引条目数；未删除磁盘文件。
    pub removed_ignored: u32,
    /// 新路径中因旧候选或新候选不唯一而未重绑的数量。
    pub ambiguous: u32,
    pub deferred: u32,
    pub thumbs_pending: u32,
    pub thumbs_failed: u32,
    pub ffmpeg_available: bool,
    /// false 表示未用本轮扫描判定缺失，也未执行自动重绑。
    pub complete: bool,
}

/// `import_dropped_paths` 的返回值；失败条目不抹去已完成的工作。
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportDropResult {
    /// 实际复制成功的文件数（包括所拖目录中的文件）。
    pub copied: u32,
    // 已在目标目录中的普通文件；本次只刷新索引，未复制文件。
    pub in_place: u32,
    pub mounted: u32,
    pub mounted_root_ids: Vec<String>,
    // 源被占用、本次未导入，须解除占用后重新选择；不计入 skipped。
    pub locked_sources: u32,
    pub skipped: u32,
    /// 因冲突更名的顶层文件或目录数。
    pub renamed: u32,
    pub warnings: Vec<String>,
}

/// 已挂载根内的物理子目录；计数仅含在线索引位置，根本身由 `RootInfo` 表示。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderNode {
    pub root_id: String,
    pub rel_dir: String,
    pub parent_rel_dir: Option<String>,
    pub name: String,
    pub direct_count: u32,
    pub total_count: u32,
    pub modified_at: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct AssetCardQuery {
    pub root_id: Option<String>,
    pub media_type: Option<MediaType>,
    #[ts(optional = nullable)]
    pub folder_rel_path: Option<String>,
    #[ts(optional)]
    pub include_subfolders: Option<bool>,
    #[ts(optional = nullable)]
    pub search_text: Option<String>,
    #[ts(optional = nullable)]
    pub tag_prefix: Option<String>,
    #[ts(optional = nullable)]
    pub min_rating: Option<u8>,
    #[ts(optional = nullable)]
    pub color_lab: Option<LabColor>,
    #[ts(optional = nullable)]
    pub color_tolerance: Option<f64>,
    #[ts(optional = nullable)]
    pub only_with_notes: Option<bool>,
    #[ts(optional = nullable)]
    pub sort_field: Option<AssetSortField>,
    #[ts(optional = nullable)]
    pub sort_dir: Option<AssetSortDir>,
    #[ts(optional = nullable)]
    pub media_kinds: Option<Vec<CardMediaKind>>,
    #[ts(optional = nullable)]
    pub rights_badges: Option<Vec<CardRightsFilter>>,
    // A null member matches unmarked audio and video; an empty list adds no filter.
    #[ts(optional = nullable)]
    pub copyright_statuses: Option<Vec<Option<super::CopyrightStatus>>>,
    #[ts(optional = nullable)]
    pub ratings: Option<Vec<u8>>,
    #[ts(optional = nullable)]
    pub duration_min_secs: Option<f64>,
    #[ts(optional = nullable)]
    pub duration_max_secs: Option<f64>,
    #[ts(optional = nullable)]
    pub imported_within: Option<ImportedWithin>,
    #[ts(optional = nullable)]
    pub untagged: Option<bool>,
    #[ts(optional = nullable)]
    pub has_note: Option<bool>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AssetCardPage {
    pub items: Vec<AssetCardView>,
    #[ts(type = "number")]
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AssetPathInfo {
    pub abs_path: String,
    // 索引中的字节数；十进制字符串避免 IPC 的整数精度损失。
    pub size_bytes: String,
    pub thumb_abs_path: Option<String>,
    pub video_codec: Option<String>,
    pub card: AssetCardView,
}

/// 前端拼接缩略图 asset URL 所需的运行时目录；只含静态 scope 已放行的缓存根。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RuntimePaths {
    /// 缩略图缓存根绝对路径；`AssetCardView.thumb_rel_path` 相对于它。
    pub thumbs_root_dir: String,
}

/// 原生 OLE 拖出的结束方式。允许效果仅 COPY，绝不移动原件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DragEffect {
    // 目标接受并以复制方式放下（资源管理器复制、Premiere 导入）。
    Copied,
    // 用户按 Esc / 右键取消，或在不接受文件的位置松手。
    Cancelled,
    // 未发起（IPC 往返期间主键已松开）或目标拒绝放下。
    None,
}

/// `start_asset_drag` 的返回值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DragOutcome {
    pub effect: DragEffect,
    /// 去重并通过在线复验、实际写入 CF_HDROP 的文件数。
    pub file_count: u32,
    /// ClipEX 是否以管理员令牌运行；与目标程序完整性级别不同时 UIPI 会静默拦截拖放。
    pub elevated: bool,
}
