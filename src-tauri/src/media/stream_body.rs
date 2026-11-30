// 职责：向已授权连接发送有限缓存文件或有背压的实时音视频。
// 输入：已验证会话、单一 HTTP 字节范围、TCP 连接和取消令牌。
// 输出：标准单范围 MP4 响应或按未知长度传输的 fMP4 数据。
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use uuid::Uuid;

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::cancel::CancelToken;

use super::remux::audio;
use super::stream_http::{error, response, write, Range, Request};
use super::stream_slot;
use super::transcode;
use super::video_contract::PreviewMode;
use super::video_probe::{SourceStamp, VideoProbe};

pub(super) async fn cancellation(token: &CancelToken) {
    while !token.is_cancelled() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn mime(audio_only: bool) -> &'static str {
    if audio_only {
        "audio/mp4"
    } else {
        "video/mp4"
    }
}

async fn file(
    socket: &mut TcpStream,
    request: Request,
    path: &Path,
    audio_only: bool,
) -> io::Result<()> {
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return error(socket, "410 Gone").await;
    };
    let len = file.metadata().await?.len();
    let mut signature = [0u8; 8];
    if len < 24 || file.read_exact(&mut signature).await.is_err() || &signature[4..] != b"ftyp" {
        return error(socket, "410 Gone").await;
    }
    let Some((start, end, partial)) = request.range.finite(len) else {
        return response(
            socket,
            "416 Range Not Satisfiable",
            &format!(
                "Content-Range: bytes */{len}\r\nContent-Length: 0\r\nAccept-Ranges: bytes\r\n{}",
                request.cors
            ),
        )
        .await;
    };
    let mut remaining = end + 1 - start;
    let (status, extra) = if partial {
        (
            "206 Partial Content",
            format!("Content-Range: bytes {start}-{end}/{len}\r\n"),
        )
    } else {
        ("200 OK", String::new())
    };
    let content_type = mime(audio_only);
    response(socket, status, &format!("Content-Type: {content_type}\r\nContent-Length: {remaining}\r\nAccept-Ranges: bytes\r\n{extra}{}", request.cors)).await?;
    if request.head {
        return Ok(());
    }
    file.seek(io::SeekFrom::Start(start)).await?;
    let mut buffer = [0; 32 * 1024];
    while remaining != 0 {
        let max = remaining.min(buffer.len() as u64) as usize;
        let len = file.read(&mut buffer[..max]).await?;
        if len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "preview cache shortened",
            ));
        }
        write(socket, &buffer[..len]).await?;
        remaining -= len as u64;
    }
    socket.shutdown().await
}

pub(super) struct LiveInput {
    pub ffmpeg: PathBuf,
    pub path: PathBuf,
    pub stamp: SourceStamp,
    pub probe: VideoProbe,
    pub mode: PreviewMode,
    pub start: f64,
}

pub(super) fn live_range(range: Range) -> bool {
    matches!(range, Range::Full | Range::From(0, None))
}

async fn live_head(
    socket: &mut (impl tokio::io::AsyncWrite + Unpin),
    cors: &str,
    audio_only: bool,
) -> io::Result<()> {
    let content_type = mime(audio_only);
    let headers = format!(
        "Content-Type: {content_type}\r\nAccept-Ranges: none\r\nTransfer-Encoding: chunked\r\n{cors}"
    );
    response(socket, "200 OK", &headers).await
}

pub(super) async fn live(
    mut socket: TcpStream,
    input: LiveInput,
    generation: CancelToken,
    cors: &str,
) -> io::Result<()> {
    let (mut read, mut write_half) = socket.split();
    let stop = Connection(CancelToken::new());
    let (sender, mut receiver) = mpsc::channel(4);
    let audio_only = input.probe.audio_only;
    let send = async {
        let epoch = generation.clone();
        let connection = stop.0.clone();
        let work = stream_slot::enqueue(generation.clone(), stop.0.clone(), move |lease| {
            if SourceStamp::read(&input.path)? != input.stamp {
                return Err(io::Error::other("preview source changed"));
            }
            let encode = if audio_only {
                audio::live
            } else {
                transcode::live
            };
            encode(
                lease,
                &input.ffmpeg,
                &input.path,
                &input.probe,
                input.mode,
                input.start,
                sender,
            )
            .inspect_err(|error| {
                if !epoch.is_cancelled() && !connection.is_cancelled() {
                    eprintln!("ClipEX: live preview transcode failed: {error}");
                }
            })
        })
        .await?;
        let first = match tokio::time::timeout(Duration::from_secs(8), receiver.recv()).await {
            Ok(Some(first)) => first,
            Ok(None) => return error(&mut write_half, "503 Service Unavailable").await,
            Err(_) => {
                if !generation.is_cancelled() {
                    eprintln!("ClipEX: live preview timed out before the first bytes");
                }
                stop.0.cancel();
                return error(&mut write_half, "503 Service Unavailable").await;
            }
        };
        live_head(&mut write_half, cors, audio_only).await?;
        chunk(&mut write_half, &first).await?;
        while let Some(data) = receiver.recv().await {
            chunk(&mut write_half, &data).await?;
        }
        // A failed encoder must not pretend it transferred a complete HTTP response.
        work.await??;
        write_half.write_all(b"0\r\n\r\n").await?;
        write_half.shutdown().await
    };
    let mut unsolicited = [0; 1];
    tokio::select! {
        result = send => result,
        _ = read.read(&mut unsolicited) => Ok(()),
        () = cancellation(&generation) => Ok(()),
        // Bound a stalled socket even if it has stopped draining the encoder queue.
        () = tokio::time::sleep(transcode::LIVE_TIMEOUT) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "preview connection timeout",
        )),
    }
}

async fn chunk(socket: &mut (impl tokio::io::AsyncWrite + Unpin), data: &[u8]) -> io::Result<()> {
    // Chromium may stop reading while paused or while its media buffer is full. The outer
    // select still interrupts a blocked write on cancellation, disconnect or overall deadline.
    socket
        .write_all(format!("{:X}\r\n", data.len()).as_bytes())
        .await?;
    socket.write_all(data).await?;
    socket.write_all(b"\r\n").await
}

struct Connection(CancelToken);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub(super) struct Session {
    pub(super) asset: Uuid,
    pub(super) mode: PreviewMode,
    pub(super) start: f64,
    pub(super) source: PathBuf,
    pub(super) stamp: SourceStamp,
    pub(super) body: Body,
    pub(super) audio_only: bool,
    pub(super) streaming: AtomicBool,
}

pub(super) enum Body {
    Cached(PathBuf),
    Live(VideoProbe),
}

impl Session {
    pub(super) async fn send(
        &self,
        mut socket: TcpStream,
        request: Request,
        ffmpeg: Option<PathBuf>,
        generation: CancelToken,
    ) -> io::Result<()> {
        match &self.body {
            Body::Cached(path) => tokio::select! {
                result = file(&mut socket, request, path, self.audio_only) => result,
                () = cancellation(&generation) => Ok(()),
            },
            Body::Live(probe) => {
                if !live_range(request.range) {
                    return error(&mut socket, "416 Range Not Satisfiable").await;
                }
                if request.head {
                    return live_head(&mut socket, request.cors, self.audio_only).await;
                }
                if self.streaming.swap(true, Ordering::AcqRel) {
                    return error(&mut socket, "409 Conflict").await;
                }
                let _streaming = Streaming(&self.streaming);
                let Some(ffmpeg) = ffmpeg else {
                    return error(&mut socket, "503 Service Unavailable").await;
                };
                live(
                    socket,
                    LiveInput {
                        ffmpeg,
                        path: self.source.clone(),
                        stamp: self.stamp,
                        probe: probe.clone(),
                        mode: self.mode,
                        start: self.start,
                    },
                    generation,
                    request.cors,
                )
                .await
            }
        }
    }
}

struct Streaming<'a>(&'a AtomicBool);

impl Drop for Streaming<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
