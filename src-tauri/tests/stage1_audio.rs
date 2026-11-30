// 职责：验证真实音频从增量扫描到离线波形缓存的交付路径。
// 输入：FFmpeg 合成短 WAV、坏音频以及模拟 STEP 05-B 的旧元数据。
// 输出：WebP 格式、可见画面、尺寸、时长、零重哈希补图与错误降级断言。
use std::{fs, process::Command};

use clipex_lib::models::{AssetCardView, MediaType, ThumbStatus};
use image::{ImageFormat, ImageReader};

#[path = "support/stage1.rs"]
mod support;
use support::Library;

#[test]
fn scan_builds_visible_webp_and_backfills_old_audio_without_rehashing() {
    if !tools_present() {
        return;
    }
    let lib = Library::new();
    let name = "wave 预览.wav";
    let path = lib.root.join(name);
    let generated = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
        .args(["sine=frequency=440:duration=2", "-c:a", "pcm_s16le"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );
    let original = fs::read(&path).unwrap();
    fs::write(lib.root.join("broken.wav"), b"not a wav").unwrap();
    let first = lib.scan(false);
    assert_eq!(
        (first.files_hashed, first.indexed, first.thumbs_failed),
        (2, 2, 1)
    );
    let initial = lib.card(name);
    let cache = check_waveform(&lib, &initial);
    assert!(first.ffmpeg_available);
    assert_eq!(initial.duration_ms, Some(2000));
    let broken = lib.card("broken.wav");
    assert_eq!(broken.thumb_status, Some(ThumbStatus::Failed));
    assert!(broken.thumb_rel_path.is_none());

    fs::remove_file(cache).unwrap();
    let id = initial.asset_id.clone();
    lib.state
        .db
        .writer()
        .execute(move |conn| {
            conn.execute(
                "UPDATE media_meta SET thumb_status='unsupported', thumb_rel_path=NULL,
                width=NULL, height=NULL WHERE asset_id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(lib.card(name).thumb_status, Some(ThumbStatus::Unsupported));

    let second = lib.scan(false);
    assert_eq!((second.files_hashed, second.unchanged), (0, 2));
    let rebuilt = lib.card(name);
    assert_eq!(rebuilt.asset_id, initial.asset_id);
    let ready = check_waveform(&lib, &rebuilt);
    let idle = lib.scan(false);
    assert_eq!((idle.files_hashed, idle.unchanged, idle.indexed), (0, 2, 0));
    assert!(ready.is_file());
    assert_eq!(fs::read(path).unwrap(), original);
    let resolved = lib
        .state
        .db
        .resolve_asset_path(&rebuilt.asset_id, &lib.state.data_dir)
        .unwrap();
    assert_eq!(resolved.size_bytes, original.len().to_string());
}

fn tools_present() -> bool {
    for tool in ["ffmpeg", "ffprobe"] {
        match Command::new(tool).arg("-version").output() {
            Ok(version) => assert!(version.status.success(), "{tool} -version failed"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("{tool} is absent; waveform integration case requires both tools");
                return false;
            }
            Err(error) => panic!("failed to start {tool}: {error}"),
        }
    }
    true
}

fn check_waveform(lib: &Library, card: &AssetCardView) -> std::path::PathBuf {
    assert_eq!(card.media_type, Some(MediaType::Audio));
    assert_eq!(card.thumb_status, Some(ThumbStatus::Ready));
    assert_eq!((card.width, card.height), (Some(320), Some(180)));
    let relative = card.thumb_rel_path.as_deref().unwrap();
    assert_eq!(
        relative,
        format!("{}/{}.webp", &card.asset_id[..2], card.asset_id)
    );
    let cache = lib.state.data_dir.join("thumbs").join(relative);
    let reader = ImageReader::open(&cache)
        .unwrap()
        .with_guessed_format()
        .unwrap();
    assert_eq!(reader.format(), Some(ImageFormat::WebP));
    let pixels = reader.decode().unwrap().into_rgba8();
    assert_eq!(pixels.dimensions(), (320, 180));
    assert!(pixels
        .enumerate_pixels()
        .any(|(x, _, p)| x > 290 && p[3] > 0 && p[2] > p[0]));
    cache
}
