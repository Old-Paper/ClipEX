// 职责：生成合成媒体并封装隔离的 AI 服务和素材库夹具。
// 输入：本机 FFmpeg/FFprobe、测试临时目录、回环端点及可控剪辑器状态。
// 输出：读取真实媒体的测试实例及对内存 MP3 解码的有界验证。
use super::{stage1::Library, stage4a_media::Tools};
use base64::prelude::{Engine as _, BASE64_STANDARD};
use clipex_lib::{
    ai::AiService,
    models::{AiConfigUpdate, AiProviderKind, NoteWriteResult},
};
use image::GenericImageView;
use serde_json::Value;
use std::{
    ffi::OsString,
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub const IMAGE: &str = "synthetic-private-original.png";
pub const VIDEO: &str = "synthetic-private-sequence.mp4";
pub const AUDIO: &str = "synthetic-private-recording.wav";
pub const KEY: &str = "synthetic-secret-not-a-provider-key-87QX";
pub const NOTE: &str = "不能覆盖的手写旁注";

pub fn config(url: &str, key: Option<&str>) -> AiConfigUpdate {
    AiConfigUpdate {
        enabled: true,
        preset: None,
        disable_thinking: false,
        provider_kind: AiProviderKind::Local,
        base_url: url.into(),
        model_id: "fixture-model".into(),
        audio_enabled: true,
        api_key: key.map(str::to_owned),
        batch_interval_ms: None,
    }
}

pub struct Fixture {
    pub service: Arc<AiService>,
    pub editor: Arc<AtomicBool>,
    pub stage: PathBuf,
    pub library: Library,
}

impl Fixture {
    pub fn new() -> Self {
        let library = Library::new();
        let editor = Arc::new(AtomicBool::new(false));
        let stage = library.state.data_dir.join("synthetic-ai-stage");
        let service = Self::open(&library, &stage, editor.clone());
        Self {
            service,
            editor,
            stage,
            library,
        }
    }

    fn open(library: &Library, stage: &PathBuf, editor: Arc<AtomicBool>) -> Arc<AiService> {
        let mut service = AiService::new(
            library.state.db.clone(),
            library.state.data_dir.clone(),
            None,
            move || editor.load(Ordering::Acquire),
        );
        service.restrict_to_local(stage.clone());
        Arc::new(service)
    }

    pub fn reopened(&self) -> Arc<AiService> {
        Self::open(&self.library, &self.stage, self.editor.clone())
    }

    pub fn write_image(&self, name: &str, seed: u8) {
        let img = image::RgbImage::from_fn(1200, 760, |x, y| {
            image::Rgb([seed.wrapping_add(x as u8), y as u8, seed ^ y as u8])
        });
        img.save(self.library.root.join(name)).unwrap();
    }

    pub fn synthesize(&self) -> Tools {
        let tools = Tools::find();
        self.write_image(IMAGE, 33);
        tools.encode(
            &self.library.root.join(VIDEO),
            "testsrc2=size=1280x720:rate=12:duration=4",
            &[
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ],
        );
        tools.encode(
            &self.library.root.join(AUDIO),
            "sine=frequency=440:sample_rate=48000:duration=31",
            &["-c:a", "pcm_s16le", "-ac", "2"],
        );
        assert_eq!(self.library.scan(false).indexed, 3);
        tools
    }

    pub fn id(&self, name: &str) -> String {
        self.library.card(name).asset_id
    }

    pub fn seed_note(&self, asset_id: &str) -> i64 {
        let state = &self.library.state;
        let NoteWriteResult::Saved(saved) = state
            .db
            .upsert_note(asset_id, NOTE.into(), None, &state.device_id)
            .unwrap()
        else {
            panic!("initial note unexpectedly conflicted");
        };
        saved.updated_at
    }

    pub fn assert_no_scratch(&self) {
        match fs::read_dir(&self.stage) {
            Ok(mut entries) => assert!(entries.next().is_none(), "AI scratch directory not empty"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("could not verify AI scratch: {error}"),
        }
    }
}

fn decode_image(part: &Value, mime: &str) -> Vec<u8> {
    assert_eq!(part["type"], "image_url");
    let uri = part["image_url"]["url"].as_str().unwrap();
    let prefix = format!("data:{mime};base64,");
    BASE64_STANDARD
        .decode(uri.strip_prefix(&prefix).unwrap())
        .unwrap()
}

pub fn assert_image(part: &Value, source: &[u8]) {
    let uri = part["image_url"]["url"].as_str().unwrap();
    let (mime, format, max_edge) = if uri.starts_with("data:image/webp;") {
        ("image/webp", image::ImageFormat::WebP, 360)
    } else {
        ("image/jpeg", image::ImageFormat::Jpeg, 512)
    };
    let bytes = decode_image(part, mime);
    let img = image::load_from_memory_with_format(&bytes, format).unwrap();
    assert!(img.width().max(img.height()) <= max_edge);
    assert!(bytes.len() <= 256 * 1024);
    assert_ne!(bytes, source);
}

pub fn assert_video(part: &Value, source: &[u8]) {
    let bytes = decode_image(part, "image/jpeg");
    assert!(bytes.len() <= 256 * 1024);
    assert_ne!(bytes, source);
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).unwrap();
    let (w, h) = img.dimensions();
    assert!((3..=960).contains(&w) && (1..=320).contains(&h) && w > h * 3);
    let width = w / 3;
    let frames = [0, 1, 2].map(|i| img.crop_imm(i * width, 0, width, h).into_rgb8());
    for i in 0..3 {
        for j in i + 1..3 {
            // JPEG variance at a seam is not evidence of distinct frames.
            let visible_delta = frames[i]
                .pixels()
                .zip(frames[j].pixels())
                .filter(|(a, b)| a.0.into_iter().zip(b.0).any(|(v, w)| v.abs_diff(w) > 32))
                .count();
            assert!(
                visible_delta > (width * h / 100) as usize,
                "collage frames are not distinct: {i}, {j}"
            );
        }
    }
}

pub fn assert_audio(tools: &Tools, part: &Value, source: &[u8]) {
    assert_eq!(part["type"], "input_audio");
    assert_eq!(part["input_audio"]["format"], "mp3");
    let bytes = BASE64_STANDARD
        .decode(part["input_audio"]["data"].as_str().unwrap())
        .unwrap();
    assert!(bytes.len() <= 256 * 1024);
    assert_ne!(bytes, source);
    let info = probe_mp3(tools, bytes);
    assert_eq!(info["streams"][0]["codec_name"], "mp3");
    assert_eq!(info["streams"][0]["sample_rate"], "24000");
    assert_eq!(info["streams"][0]["channels"], 1);
    assert_eq!(info["streams"][0]["bit_rate"], "48000");
    let duration: f64 = info["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|packet| {
            packet["duration_time"]
                .as_str()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        })
        .sum();
    assert!(
        (24.8..=25.0).contains(&duration),
        "uploaded MP3 is {duration} s"
    );
}

fn probe_mp3(tools: &Tools, mp3: Vec<u8>) -> Value {
    let mut child = Command::new(&tools.ffprobe)
        .args(
            [
                "-v",
                "error",
                "-protocol_whitelist",
                "pipe",
                "-f",
                "mp3",
                "-i",
                "pipe:0",
                "-show_entries",
                "stream=codec_name,sample_rate,channels,bit_rate:packet=duration_time",
                "-of",
                "json",
            ]
            .map(OsString::from),
        )
        .env_remove("FFREPORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let writer = thread::spawn(move || input.write_all(&mp3).unwrap());
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        (&mut output)
            .take(256 * 1024)
            .read_to_end(&mut data)
            .unwrap();
        data
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "ffprobe rejected uploaded MP3: {status}");
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("ffprobe upload inspection timed out");
        }
        thread::sleep(Duration::from_millis(10));
    }
    writer.join().unwrap();
    serde_json::from_slice(&reader.join().unwrap()).unwrap()
}
