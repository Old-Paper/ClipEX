// 职责：回归共享源文件读取、有界图片头及本地进程超时。
// 输入：临时合成素材和可选的本机 FFmpeg sidecar。
// 输出：安全路径、缩略图以及超时分类断言；不访问真实库。
use super::*;
use crate::media::fingerprint::{current_version, file_version, open_original};

const ID: &str = "abcd1234-1234-1234-1234-123456789abc";

#[test]
fn oversized_png_header_is_usable_without_decoding_pixels() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("huge.png");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&20_000u32.to_be_bytes());
    png.extend_from_slice(&19_000u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    fs::write(&source, png).unwrap();
    let file = open_original(&source).unwrap();
    let cache = temp.path().join("thumbs");
    let result = background_probe(
        &source,
        &file,
        ID,
        &cache,
        MediaType::Image,
        "png",
        &MediaTools::default(),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!((result.width, result.height), (Some(20_000), Some(19_000)));
    assert_eq!(result.thumb_status, ThumbStatus::Failed);
    assert!(!cache.exists());
}

#[test]
fn cache_generation_is_bound_to_the_asset_and_canonical_shard() {
    let other = uuid::Uuid::new_v4().to_string();
    let key = format!("{ID}.{other}");
    let path = thumbnail_rel_path(&key);
    assert!(valid_thumbnail_rel_path(ID, &path));
    assert!(!valid_thumbnail_rel_path(&other, &path));
    assert!(!valid_thumbnail_rel_path(ID, &format!("xx/{key}.webp")));
    assert!(thumbnail_rel_path(&format!("{ID}.../{other}")).is_empty());
}

#[cfg(windows)]
#[test]
fn shared_media_handle_allows_writer_and_rename_and_rejects_replacement() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("leaf.png");
    let renamed = temp.path().join("former.png");
    fs::write(&source, b"old").unwrap();
    let reader = open_original(&source).unwrap();
    let original = file_version(&reader).unwrap();
    let writer = File::options().write(true).open(&source).unwrap();
    fs::rename(&source, &renamed).unwrap();
    fs::write(&source, b"new").unwrap();
    assert_ne!(current_version(&source).unwrap(), original);
    assert_eq!(file_version(&reader).unwrap(), original);
    drop(writer);
    let _exclusive = File::options()
        .write(true)
        .share_mode(0)
        .open(&source)
        .unwrap();
    let error = open_original(&source).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(32));
}

#[cfg(windows)]
#[test]
fn optional_ffmpeg_uses_verified_handle_even_after_source_path_is_replaced() {
    use std::process::Command;
    let cancel = CancelToken::new();
    let tools = MediaTools::discover(None, &cancel);
    let Some(ffmpeg) = tools.ffmpeg.as_ref().filter(|_| tools.ffprobe.is_some()) else {
        assert!(
            std::env::var_os("CLIPEX_TEST_REQUIRE_SEEKABLE_FFMPEG").is_none(),
            "local FFmpeg and FFprobe with the fd protocol are required for this gate"
        );
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("camera.mp4");
    let renamed = temp.path().join("camera-previous.mp4");
    assert!(Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x32:r=25",
            "-t",
            "0.1",
            "-an",
            "-c:v",
            "mpeg4",
            "-f",
            "mp4"
        ])
        .arg(&source)
        .status()
        .unwrap()
        .success());
    let file = open_original(&source).unwrap();
    fs::rename(&source, renamed).unwrap();
    fs::write(&source, b"different file at original path").unwrap();
    let cache = temp.path().join("thumbs");
    let result = background_probe(
        &source,
        &file,
        ID,
        &cache,
        MediaType::Video,
        "mp4",
        &tools,
        &cancel,
    )
    .unwrap();
    assert_eq!((result.width, result.height), (Some(64), Some(32)));
    assert_eq!(result.thumb_status, ThumbStatus::Ready);
}

#[cfg(windows)]
#[test]
fn process_poll_reports_a_finite_timeout_and_cancel_separately() {
    use base64::Engine;
    use std::time::{Duration, Instant};
    let executable = Path::new(&std::env::var_os("SystemRoot").unwrap())
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let temp = tempfile::tempfile().unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(
        "Start-Sleep -Seconds 10"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let args = ["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded].map(Into::into);
    let cancel = CancelToken::new();
    let start = Instant::now();
    assert_eq!(
        process::run_source(
            &executable,
            &args,
            Duration::from_millis(250),
            4096,
            &cancel,
            &temp
        ),
        Err(process::ToolError::TimedOut)
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    cancel.cancel();
    assert_eq!(
        process::run_source(
            &executable,
            &args,
            Duration::from_secs(5),
            4096,
            &cancel,
            &temp
        ),
        Err(process::ToolError::Cancelled)
    );
}
