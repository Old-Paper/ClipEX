// 职责：从本地音频素材提取可选的附加封面。
// 输入：已授权素材、源版本、探测的 attached_pic 流索引与取消世代。
// 输出：有尺寸、字节和时间上限的 PNG data URL，失败不阻止播放。
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::cancel::CancelToken;
use crate::media::stream_slot::{self, Output};
use crate::media::transcode::{argv, input};
use crate::media::video_probe::{SourceStamp, VideoProbe};

use super::PreviewEngine;

const EDGE: u32 = 320;
const BYTE_LIMIT: usize = 384 * 1024;
const COVER_TIMEOUT: Duration = Duration::from_millis(1500);

impl PreviewEngine {
    pub(super) async fn prepare_cover(
        &self,
        asset: Uuid,
        path: PathBuf,
        stamp: SourceStamp,
        probe: &VideoProbe,
        ffmpeg: Option<PathBuf>,
        generation: &CancelToken,
    ) -> io::Result<Option<String>> {
        self.validate(asset, path.clone(), stamp).await?;
        let (Some(index), Some(ffmpeg)) = (
            probe.cover_stream_index.filter(|_| probe.audio_only),
            ffmpeg,
        ) else {
            return Ok(None);
        };
        let cover = extract(ffmpeg, path.clone(), stamp, index, generation).await;
        if generation.is_cancelled() {
            return Err(stream_slot::cancelled());
        }
        self.validate(asset, path, stamp).await?;
        Ok(match cover {
            Ok(url) => Some(url),
            Err(error) => {
                eprintln!("ClipEX: attached cover unavailable: {error}");
                None
            }
        })
    }
}

async fn extract(
    ffmpeg: PathBuf,
    path: PathBuf,
    stamp: SourceStamp,
    index: u32,
    generation: &CancelToken,
) -> io::Result<String> {
    let stop = CancelOnDrop(CancelToken::new());
    let collect = async {
        let (sender, mut receiver) = mpsc::channel(2);
        let work = stream_slot::enqueue(generation.clone(), stop.0.clone(), move |lease| {
            if SourceStamp::read(&path)? != stamp {
                return Err(io::Error::other("preview source changed"));
            }
            let mut args = input(&path, 0.0)?;
            let fit = format!("min(1,{EDGE}/max(iw,ih))");
            let scale = format!("scale=w='max(1,round(iw*{fit}))':h='max(1,round(ih*{fit}))'");
            args.extend(argv(&[
                "-map",
                &format!("0:{index}"),
                "-an",
                "-sn",
                "-dn",
                "-frames:v",
                "1",
                "-vf",
                &scale,
                "-threads",
                "1",
                "-c:v",
                "png",
                "-pix_fmt",
                "rgb24",
                "-f",
                "image2pipe",
                "pipe:1",
            ]));
            let status = lease.run(&ffmpeg, &args, COVER_TIMEOUT, Output::Stream(&sender))?;
            if !status.success() {
                return Err(io::Error::other(format!(
                    "cover extraction failed ({status})"
                )));
            }
            Ok(())
        })
        .await?;
        let mut png = Vec::new();
        while let Some(chunk) = receiver.recv().await {
            if png.len() + chunk.len() > BYTE_LIMIT {
                return Err(invalid_cover());
            }
            png.extend_from_slice(&chunk);
        }
        work.await??;
        if !png_size_ok(&png) {
            return Err(invalid_cover());
        }
        Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    };
    tokio::time::timeout(COVER_TIMEOUT, collect)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "cover extraction timed out"))?
}

fn invalid_cover() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid or oversized PNG cover")
}

fn png_size_ok(png: &[u8]) -> bool {
    png.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
        && png.get(16..24).is_some_and(|dimensions| {
            dimensions.chunks_exact(4).all(|size| {
                (1..=EDGE).contains(&u32::from_be_bytes(size.try_into().expect("four bytes")))
            })
        })
}

struct CancelOnDrop(CancelToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
