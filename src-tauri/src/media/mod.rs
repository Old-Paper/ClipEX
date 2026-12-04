// 职责：汇总本地扫描、媒体探测及缩略图子模块。
// 输入：挂载根、媒体文件及阶段 1 资源预算。
// 输出：扫描及采样入口、缩略图规格与资源上限。
pub(crate) mod color;
mod enrichment;
mod enrichment_work;
mod fast_index;
pub use fast_index::scan_root_fast;
pub(crate) use enrichment::EnrichmentQueue;
pub(crate) mod fingerprint;
pub(crate) mod ignore_rules;
pub(crate) mod live_events;
pub(crate) mod live_index;
pub(crate) mod live_queue;
mod live_watch;
pub(crate) mod paths;
pub(crate) mod probe;
pub mod proxy_cache;
mod reconcile;
mod remux;
mod scan;
mod scan_batch;
pub mod specs;
pub mod still_contract;
mod still_decode;
pub mod still_http;
pub mod still_worker;
mod stream_body;
mod stream_http;
pub mod stream_server;
mod stream_slot;
pub mod transcode;
pub mod video_contract;
pub mod video_error;
pub mod video_probe;
mod walk;

pub use fingerprint::fast_fingerprint;
pub fn scan_root(
    state: &crate::state::AppState,
    root_id: &str,
    force_rehash: bool,
    cancel: &crate::cancel::CancelToken,
) -> Result<crate::models::ScanSummary, crate::models::IpcError> {
    let summary = scan::scan_index(state, root_id, force_rehash, cancel)?;
    if summary.complete && summary.deferred == 0 && !cancel.is_cancelled() {
        crate::billfish::import_after_scan(state, root_id);
    }
    Ok(summary)
}

/// 缩略图最长边（像素），格式 WebP。
pub const THUMB_MAX_EDGE_PX: u32 = 320;
/// 建图并发初值。
pub const THUMB_CONCURRENCY_INIT: usize = 1;
/// 建图结果每批最多提交条数。
pub const THUMB_COMMIT_BATCH: usize = 100;
/// 阶段 1 直接回退 320px 封面的格式（小写扩展名或编码名）。
pub const PREVIEW_FALLBACK: &[&str] = &["mkv", "hevc", "h265"];
