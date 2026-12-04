// 职责：定义视频预览协商与播放路线的跨进程数据契约。
// 输入：已入库素材 UUID、预览模式、目标时间和单调递增代数。
// 输出：播放路线、该代数的安全 URL 或原生源路径、真实总时长和起点。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::models::IpcError;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    Hover,
    #[serde(rename = "quicklook")]
    Quicklook,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackRoute {
    Direct,
    RemuxCache,
    LiveStream,
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct VideoPreviewRequest {
    pub asset_id: String,
    pub mode: PreviewMode,
    pub start_sec: f64,
    #[serde(default)]
    pub force_transcode: bool,
    #[ts(type = "number")]
    pub epoch: u64,
}

#[derive(Clone, Serialize, TS)]
pub struct VideoPreviewSession {
    pub route: PlaybackRoute,
    pub url: String,
    pub native_path: Option<String>,
    pub audio_only: bool,
    pub cover_data_url: Option<String>,
    // Display only if the media element reports an error for this live session.
    pub transcode_error: Option<IpcError>,
    pub duration_ms: f64,
    pub start_sec: f64,
}
