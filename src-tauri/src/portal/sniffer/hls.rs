// 职责：通过公网验证传输将有界 HLS 点播流物化为私有本地文件。
// 输入：HLS 响应、暂存路径、共享媒体引擎及传输预算。
// 输出：仅本地转封装的 MP4 或 M4A；失败后不保留临时文件。
#[path = "hls_mux.rs"]
mod mux;
#[path = "hls_parse.rs"]
mod parse;
#[cfg(test)]
#[path = "hls_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "hls_offline_tests.rs"]
mod offline_tests;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use reqwest::Response;
use url::Url;

use crate::media_engine::MediaEngine;
use crate::models::IpcError;

use super::http::{content_type, copy_body, disk, error, join_url, media_body, too_large, Net};
use super::{is_playlist, Downloaded};
use parse::{invalid, Line, Playlist, Resource};

const MAX_PLAYLIST: u64 = 512 * 1024;
const MAX_HLS: u64 = 768 * 1024 * 1024;
const MAX_SEGMENT: u64 = 64 * 1024 * 1024;
const MAX_MAP: u64 = 8 * 1024 * 1024;
const MAX_MASTER_DEPTH: usize = 3;

pub(super) async fn download(
    response: Response,
    parent: &Path,
    media_engine: &Arc<MediaEngine>,
    net: &Net<'_>,
) -> Result<(tempfile::NamedTempFile, Downloaded), IpcError> {
    let (url, text) = media_playlist(response, net).await?;
    let Playlist::Media(lines) = parse::parse(&text)? else {
        return Err(invalid());
    };
    let media_engine = Arc::clone(media_engine);
    let cancel = net.cancel.clone();
    let tool = tokio::task::spawn_blocking(move || media_engine.tools(&cancel).ffmpeg)
        .await
        .map_err(|_| mux::failed())?;
    net.remaining()?;
    let ffmpeg = mux::require_tool(tool)?;
    let work = tempfile::Builder::new()
        .prefix("sniffer-hls-")
        .tempdir_in(parent)
        .map_err(disk)?;
    let mut local = Local {
        path: work.path(),
        base: &url,
        net,
        remaining: MAX_HLS,
        fetched: HashMap::new(),
    };
    let playlist = local.materialize(lines).await?;
    let manifest = work.path().join("input.m3u8");
    tokio::fs::write(&manifest, playlist.as_bytes())
        .await
        .map_err(disk)?;
    let remaining = net.remaining()?;
    let parent = parent.to_owned();
    let cancel = net.cancel.clone();
    // The blocking Job owns the input work directory. Until we await its result,
    // the output is also guarded by a NamedTempFile, so abandoning the future never publishes it.
    let (output, downloaded) = tokio::task::spawn_blocking(move || {
        mux::remux(ffmpeg, work, manifest, &parent, remaining, &cancel)
    })
    .await
    .map_err(|_| mux::failed())??;
    net.remaining()?;
    Ok((output, downloaded))
}

async fn media_playlist(mut response: Response, net: &Net<'_>) -> Result<(Url, String), IpcError> {
    for depth in 0..=MAX_MASTER_DEPTH {
        media_body(&response)?;
        if !content_type(&response).is_some_and(|mime| is_playlist(&mime)) {
            return Err(invalid());
        }
        let url = response.url().clone();
        let mut bytes = Vec::new();
        copy_body(response, &mut bytes, MAX_PLAYLIST, net).await?;
        let text = String::from_utf8(bytes).map_err(|_| invalid())?;
        let variant = match parse::parse(&text)? {
            Playlist::Media(_) => return Ok((url, text)),
            Playlist::Master(variant) => variant,
        };
        if depth == MAX_MASTER_DEPTH {
            break;
        }
        response = net.get(join_url(&url, variant)?).await?;
    }
    Err(invalid())
}

struct Local<'a, 'b> {
    path: &'a Path,
    base: &'a Url,
    net: &'a Net<'b>,
    remaining: u64,
    fetched: HashMap<(Resource, Url), String>,
}

impl Local<'_, '_> {
    async fn materialize(&mut self, lines: Vec<Line<'_>>) -> Result<String, IpcError> {
        let mut output = String::from("#EXTM3U\n");
        let (mut encrypted, mut have_init) = (false, false);
        for line in lines {
            match line {
                Line::Version(n) => writeln!(output, "#EXT-X-VERSION:{n}"),
                Line::Target(n) => writeln!(output, "#EXT-X-TARGETDURATION:{n}"),
                Line::Sequence(n) => writeln!(output, "#EXT-X-MEDIA-SEQUENCE:{n}"),
                Line::Duration(n) => writeln!(output, "#EXTINF:{n:.6},"),
                Line::Discontinuity => writeln!(output, "#EXT-X-DISCONTINUITY"),
                Line::Segment(uri) => {
                    let name = self
                        .fetch(Resource::Segment, uri, encrypted, have_init)
                        .await?;
                    writeln!(output, "{name}")
                }
                Line::Init(uri) => {
                    let name = self.fetch(Resource::Init, uri, encrypted, false).await?;
                    have_init = true;
                    writeln!(output, "#EXT-X-MAP:URI=\"{name}\"")
                }
                Line::Key { uri, iv } => {
                    let name = self.fetch(Resource::Key, uri, false, false).await?;
                    encrypted = true;
                    write!(output, "#EXT-X-KEY:METHOD=AES-128,URI=\"{name}\"")
                        .map_err(|_| invalid())?;
                    if let Some(iv) = iv {
                        write!(output, ",IV=0x{}", &iv[2..]).map_err(|_| invalid())?;
                    }
                    writeln!(output)
                }
                Line::NoKey => {
                    encrypted = false;
                    writeln!(output, "#EXT-X-KEY:METHOD=NONE")
                }
            }
            .map_err(|_| invalid())?;
        }
        output.push_str("#EXT-X-ENDLIST\n");
        Ok(output)
    }

    async fn fetch(
        &mut self,
        kind: Resource,
        item: &str,
        encrypted: bool,
        have_init: bool,
    ) -> Result<String, IpcError> {
        use Resource::{Init, Key, Segment};
        let url = join_url(self.base, item)?;
        let cache_key = (kind, url.clone());
        if kind != Segment {
            if let Some(name) = self.fetched.get(&cache_key) {
                return Ok(name.clone());
            }
        }
        let response = self.net.get(url).await?;
        media_body(&response)?;
        let mime = content_type(&response).ok_or_else(not_resource)?;
        let (cap, ext) = match kind {
            Key if matches!(
                mime.as_str(),
                "application/octet-stream" | "binary/octet-stream"
            ) =>
            {
                (16, "ts")
            }
            Init | Segment => {
                let ext = extension(&mime, response.url(), kind == Init || have_init, encrypted)?;
                (if kind == Init { MAX_MAP } else { MAX_SEGMENT }, ext)
            }
            _ => return Err(not_resource()),
        };
        let name = format!("media-{}.{ext}", uuid::Uuid::new_v4().simple());
        let mut output = tokio::fs::File::options()
            .write(true)
            .create_new(true)
            .open(self.path.join(&name))
            .await
            .map_err(disk)?;
        let len = copy_body(response, &mut output, cap.min(self.remaining), self.net).await?;
        if kind == Key && len != 16 {
            return Err(not_resource());
        }
        self.remaining = self.remaining.checked_sub(len).ok_or_else(too_large)?;
        if kind != Segment {
            self.fetched.insert(cache_key, name.clone());
        }
        Ok(name)
    }
}

fn extension(
    mime: &str,
    url: &Url,
    fragmented: bool,
    encrypted: bool,
) -> Result<&'static str, IpcError> {
    let ext = match mime {
        "video/mp2t" => "ts",
        "video/mp4" | "audio/mp4" | "video/iso.segment" | "audio/iso.segment" => "mp4",
        "audio/mpeg" => "mp3",
        "audio/aac" | "audio/aacp" => "aac",
        "audio/ac3" => "ac3",
        "audio/eac3" => "eac3",
        // Opaque part responses are common, but must still use one of the demuxer allowlist's
        // fixed local extensions. FFmpeg probes only materialized files, never these URLs.
        "application/octet-stream" | "binary/octet-stream" => {
            match url
                .path()
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "ts" => "ts",
                "mp4" | "m4s" | "m4a" | "cmfa" | "cmfv" => "mp4",
                "mp3" => "mp3",
                "aac" => "aac",
                "ac3" => "ac3",
                "eac3" | "ec3" => "eac3",
                _ if fragmented => "mp4",
                _ if encrypted => "ts",
                _ => return Err(not_resource()),
            }
        }
        _ => return Err(not_resource()),
    };
    Ok(ext)
}

fn not_resource() -> IpcError {
    error("sniffer_not_media", "HLS 分片不是受支持的媒体或密钥响应")
}
