// 职责：执行明确选中的素材传输和受限图片预览。
// 输入：同组有序候选、页面 Referer、独占暂存路径、共享媒体引擎和取消令牌。
// 输出：落盘素材的可信类型及扩展名，或经验证的小型图像 data URL。
#[path = "direct_body.rs"]
mod direct_body;
#[path = "hls.rs"]
mod hls;
#[path = "transport_http.rs"]
mod http;
#[path = "transport_media.rs"]
mod media;
#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Response, StatusCode};

use crate::cancel::CancelToken;
use crate::media_engine::MediaEngine;
use crate::models::{IpcError, MediaType};

use http::{content_type, copy_body, disk, error, media_body, parse_url, Net};
pub(super) use http::{verified_proxy, Scope};
use media::{format_for, Format};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(240);
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_CANDIDATES: usize = 6;
const MAX_PREVIEW: u64 = 512 * 1024;
const MAX_DIRECT: u64 = 1024 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct Downloaded {
    pub(super) extension: &'static str,
    pub(super) media_type: MediaType,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Policy {
    pub(super) scope: Scope,
    pub(super) expected: Option<MediaType>,
    pub(super) mp3_only: bool,
}

impl Policy {
    fn check(self, format: &Downloaded) -> Result<(), IpcError> {
        if self.expected.is_some_and(|kind| kind != format.media_type)
            || self.mp3_only && format.extension != ".mp3"
        {
            return Err(not_media());
        }
        Ok(())
    }
}

pub(super) async fn download(
    candidates: &[String],
    referer: &str,
    path: &Path,
    media_engine: &Arc<MediaEngine>,
    cancel: &CancelToken,
    policy: Policy,
    offline: Option<&crate::portal::phase4_fixture::Phase4Fixture>,
) -> Result<Downloaded, IpcError> {
    let mut net = Net::new(referer, cancel, DOWNLOAD_TIMEOUT).scoped(policy.scope);
    net.offline = offline;
    download_with(candidates, path, media_engine, &net, policy).await
}

async fn download_with(
    candidates: &[String],
    path: &Path,
    media_engine: &Arc<MediaEngine>,
    net: &Net<'_>,
    policy: Policy,
) -> Result<Downloaded, IpcError> {
    let parent = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or_else(|| error("sniffer_disk", "素材暂存路径无效"))?;
    let mut last = None;
    for candidate in candidates.iter().take(MAX_CANDIDATES) {
        let response = net.get(parse_url(candidate)?).await?;
        if matches!(
            response.status(),
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ) {
            last = media_body(&response).err();
            continue;
        }
        media_body(&response)?;
        let mime = content_type(&response).ok_or_else(not_media)?;
        let (file, downloaded) = if is_playlist(&mime) {
            if policy.mp3_only || policy.expected == Some(MediaType::Image) {
                return Err(not_media());
            }
            hls::download(response, parent, media_engine, net).await?
        } else {
            let format = format_for(&mime).ok_or_else(not_media)?;
            let downloaded = Downloaded {
                extension: format.extension,
                media_type: format.media_type,
            };
            policy.check(&downloaded)?;
            let file = tempfile::Builder::new()
                .prefix("sniffer-")
                .tempfile_in(parent)
                .map_err(disk)?;
            let mut output = tokio::fs::File::from_std(file.reopen().map_err(disk)?);
            copy_body(response, &mut output, MAX_DIRECT, net).await?;
            drop(output);
            (file, downloaded)
        };
        policy.check(&downloaded)?;
        let ext = downloaded.extension;
        let file = tokio::task::spawn_blocking(move || {
            direct_body::valid(file.as_file(), ext)
                .then_some(file)
                .ok_or_else(not_media)
        })
        .await
        .map_err(|_| not_media())??;
        net.remaining()?;
        file.persist_noclobber(path)
            .map_err(|err| disk(err.error))?;
        return Ok(downloaded);
    }
    Err(last.unwrap_or_else(|| error("sniffer_unavailable", "没有可用的素材候选")))
}

pub(super) async fn preview(
    url: &str,
    referer: &str,
    cancel: &CancelToken,
    offline: Option<&crate::portal::phase4_fixture::Phase4Fixture>,
) -> Result<String, IpcError> {
    let mut net = Net::new(referer, cancel, PREVIEW_TIMEOUT);
    net.offline = offline;
    preview_with(url, &net).await
}

async fn preview_with(url: &str, net: &Net<'_>) -> Result<String, IpcError> {
    let response = net.get(parse_url(url)?).await?;
    media_body(&response)?;
    let mime = content_type(&response).ok_or_else(not_media)?;
    let format = format_for(&mime)
        .filter(|value| value.preview_mime.is_some())
        .ok_or_else(not_media)?;
    preview_image(response, format, net).await
}

async fn preview_image(
    response: Response,
    format: Format,
    net: &Net<'_>,
) -> Result<String, IpcError> {
    let mut data = Vec::new();
    copy_body(response, &mut data, MAX_PREVIEW, net).await?;
    if !media::valid_preview(&data, format.extension) {
        return Err(not_media());
    }
    Ok(format!(
        "data:{};base64,{}",
        format.preview_mime.ok_or_else(not_media)?,
        STANDARD.encode(data)
    ))
}

fn is_playlist(mime: &str) -> bool {
    matches!(
        mime,
        "application/vnd.apple.mpegurl"
            | "application/x-mpegurl"
            | "application/mpegurl"
            | "audio/mpegurl"
            | "audio/x-mpegurl"
    )
}

pub(super) fn not_media() -> IpcError {
    error("sniffer_not_media", "响应不是受支持的媒体类型")
}
