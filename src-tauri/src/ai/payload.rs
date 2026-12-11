// 职责：在发送前生成有界媒体摘要，任何提交均不得读取网络或完整上传原件。
// 输入：后端已验证路径的本地素材、缓存键、资源选项和取消令牌。
// 输出：仅含受限 WebP/JPEG/MP3 字节的载荷，或固定错误。
#[path = "payload_av.rs"]
mod av;
#[path = "payload_image.rs"]
mod image;
#[path = "payload_stage.rs"]
mod staging;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;
use crate::media::paths::is_reparse_point;
use crate::models::MediaType;

use super::transport::Failure;

const MAX_BYTES: usize = 256 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(12);

pub(crate) struct Source<'a> {
    pub(crate) app_data: &'a Path,
    pub(crate) path: &'a Path,
    pub(crate) thumb_rel_path: Option<&'a str>,
    pub(crate) media_type: MediaType,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) audio_enabled: bool,
    pub(crate) media_engine: &'a crate::media_engine::MediaEngine,
    pub(crate) stage_root: Option<&'a Path>,
}

pub(super) enum Prepared {
    Send(Payload),
    ShortAudio,
}

#[derive(Clone)]
pub(crate) struct Payload {
    pub(super) parts: Vec<Part>,
    pub(super) media_type: MediaType,
    pub(super) video_duration_ms: Option<u64>,
}

#[derive(Clone)]
pub(super) struct Part {
    pub(super) mime: &'static str,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn prepare(source: &Source<'_>, cancel: &CancelToken) -> Result<Prepared, Failure> {
    let deadline = Instant::now() + TIME_LIMIT;
    check(deadline, cancel)?;
    if !source.path.is_absolute()
        || !fs::symlink_metadata(source.path).is_ok_and(|m| m.is_file() && !is_reparse_point(&m))
    {
        return Err(failed());
    }
    let prepared = match source.media_type {
        MediaType::Image => {
            let part = image::prepare(source)?;
            staging::stage(source.stage_root, &part)?;
            Prepared::Send(Payload {
                parts: vec![part],
                media_type: MediaType::Image,
                video_duration_ms: None,
            })
        }
        MediaType::Video => av::prepare(source, deadline, cancel)?,
        MediaType::Audio if source.audio_enabled => av::prepare(source, deadline, cancel)?,
        _ => return Err(unsupported()),
    };
    check(deadline, cancel)?;
    let Prepared::Send(payload) = &prepared else {
        return Ok(prepared);
    };
    let parts = &payload.parts;
    if parts.is_empty()
        || parts.iter().any(|part| part.bytes.is_empty())
        || parts.iter().map(|part| part.bytes.len()).sum::<usize>() > MAX_BYTES
    {
        return Err(failed());
    }
    Ok(prepared)
}

fn check(deadline: Instant, cancel: &CancelToken) -> Result<Duration, Failure> {
    if cancel.is_cancelled() {
        return Err(Failure::new("ai_payload_canceled", "AI 媒体采样已取消。"));
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Failure::new("ai_payload_timeout", "AI 媒体采样超时。"));
    }
    Ok(remaining)
}

fn unsupported() -> Failure {
    Failure::new(
        "ai_payload_unsupported",
        "当前格式、采样工具或音频授权不支持此素材。",
    )
}

fn failed() -> Failure {
    Failure::new(
        "ai_payload_failed",
        "无法生成符合安全与大小限制的 AI 媒体采样。",
    )
}
