// 职责：生成单帧、纯音轨及封面容器，并连接实际预览引擎。
// 输入：PATH 中的 FFmpeg/FFprobe、隔离临时目录和预览请求。
// 输出：可实际解码的媒体夹具、音视频帧数和回环 HTTP 客户端。
use super::stage4a_media::Tools;
use clipex_lib::{
    cancel::CancelToken,
    media::{
        proxy_cache::ProxyCache,
        stream_server::PreviewEngine,
        video_contract::{PreviewMode, VideoPreviewRequest, VideoPreviewSession},
        video_error::inspect_source,
    },
};
use reqwest::{Client, Url};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, process::Command, sync::Arc, time::Duration};
use uuid::Uuid;

pub const ODD: &str = "odd.mp4";
pub const DIRECT: &str = "direct.mp4";
pub const COVER: &str = "cover.mp4";
const SOUND: &str = "sine=frequency=440:sample_rate=48000:duration=1";

pub fn odd(tools: &Tools, directory: &Path) {
    tools.encode(
        &directory.join(ODD),
        "testsrc=size=321x241:rate=1:duration=1",
        &[
            "-f", "lavfi", "-i", SOUND, "-map", "0:v:0", "-map", "1:a:0", "-c:v", "libx264",
            "-pix_fmt", "yuv444p", "-c:a", "aac",
        ],
    );
}

pub fn direct(tools: &Tools, directory: &Path) {
    tools.encode(
        &directory.join(DIRECT),
        "testsrc2=size=160x90:rate=1:duration=1",
        &["-c:v", "libx264", "-pix_fmt", "yuv420p"],
    );
}

pub fn cover(tools: &Tools, directory: &Path) {
    tools.encode(
        &directory.join(COVER),
        "color=c=red:size=80x60:rate=1:duration=1",
        &[
            "-f",
            "lavfi",
            "-i",
            SOUND,
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:v",
            "mjpeg",
            "-disposition:v:0",
            "attached_pic",
            "-c:a",
            "aac",
        ],
    );
}

pub fn audio(tools: &Tools, directory: &Path, name: &str, encoder: &str) {
    tools.encode(&directory.join(name), SOUND, &["-vn", "-c:a", encoder]);
}

pub fn decoded_frames(tools: &Tools, path: &Path, stream: &str) -> u32 {
    // Unlike nb_frames, nb_read_frames proves decoding and works for fragmented MP4.
    let output = Command::new(&tools.ffprobe)
        .env_remove("FFREPORT")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-count_frames",
            "-select_streams",
            stream,
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "json",
            "-i",
        ])
        .arg(format!("file:{}", path.to_str().unwrap()))
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{path:?} {stream}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    if report["streams"].as_array().unwrap().is_empty() {
        return 0;
    }
    report["streams"][0]["nb_read_frames"]
        .as_str()
        .unwrap_or_else(|| panic!("{path:?} {stream}: {report}"))
        .parse()
        .unwrap()
}

pub struct Playback {
    pub engine: Arc<PreviewEngine>,
    ffmpeg: std::path::PathBuf,
    pub cache: Arc<ProxyCache>,
    client: Client,
    assets: HashMap<Uuid, std::path::PathBuf>,
}

impl Playback {
    pub async fn new(tools: &Tools, directory: &Path, names: &[&str]) -> Self {
        let data = directory.join("app");
        fs::create_dir(&data).unwrap();
        let cache = Arc::new(ProxyCache::new(&data).unwrap());
        let assets: HashMap<_, _> = names
            .iter()
            .map(|name| (Uuid::new_v4(), directory.join(name)))
            .collect();
        let authorized = assets.clone();
        let engine = PreviewEngine::start(
            cache.clone(),
            Arc::new(move |id| authorized.get(&id).cloned()),
        )
        .await
        .unwrap();
        let client = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        Self {
            engine,
            ffmpeg: tools.ffmpeg.clone(),
            cache,
            client,
            assets,
        }
    }

    pub async fn begin(&self, name: &str, epoch: u64) -> VideoPreviewSession {
        self.begin_at(name, epoch, 0.0).await
    }

    pub async fn begin_at(&self, name: &str, epoch: u64, start_sec: f64) -> VideoPreviewSession {
        self.session(name, epoch, start_sec, false).await
    }

    pub async fn session(
        &self,
        name: &str,
        epoch: u64,
        start_sec: f64,
        force_transcode: bool,
    ) -> VideoPreviewSession {
        let (&id, path) = self
            .assets
            .iter()
            .find(|(_, path)| path.ends_with(name))
            .unwrap();
        let cancel = self.engine.advance(epoch).unwrap();
        let (probe, stamp) = inspect_source(&self.cache, id, path, None, &cancel).unwrap();
        self.engine
            .authorize(
                VideoPreviewRequest {
                    asset_id: id.to_string(),
                    force_transcode,
                    mode: PreviewMode::Quicklook,
                    start_sec,
                    epoch,
                },
                path.clone(),
                probe,
                stamp,
                Some(self.ffmpeg.clone()),
            )
            .await
            .unwrap()
    }

    pub async fn download(&self, session: &VideoPreviewSession, mime: &str, output: &Path) {
        let url = Url::parse(&session.url).unwrap();
        assert_eq!(url.scheme(), "http");
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        let response = self.client.get(url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.headers()[reqwest::header::CONTENT_TYPE], mime);
        let bytes = response.bytes().await.unwrap();
        if mime == "video/webm" {
            assert!(bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]));
        } else {
            assert_eq!(bytes.get(4..8), Some(b"ftyp".as_slice()));
        }
        fs::write(output, bytes).unwrap();
    }
}

pub fn directory() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::Builder::new()
        .prefix("clipex-video-")
        .tempdir()
        .unwrap();
    let path = temp.path().canonicalize().unwrap();
    (temp, path)
}

pub fn inspect(
    cache: &ProxyCache,
    path: &Path,
) -> (clipex_lib::media::video_probe::VideoProbe, u64) {
    let (probe, stamp) =
        inspect_source(cache, Uuid::new_v4(), path, None, &CancelToken::new()).unwrap();
    (probe, stamp.file_size)
}
