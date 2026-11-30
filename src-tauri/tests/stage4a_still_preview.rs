// 职责：以真实离线素材回归 Windows 静帧子进程与持久化代理。
// 输入：Cargo 构建的 ClipEX.exe、独占临时文件和合成 PSD/EXR。
// 输出：档位、颜色、安全熔断、缓存命中及进程回收断言。
#![cfg(windows)]

#[path = "support/still_fixtures.rs"]
mod fixtures;

use std::{fs, path::Path, time::{Duration, Instant}};

use clipex_lib::{cancel::CancelToken, media::{proxy_cache::ProxyCache, still_contract::{StillError, StillTier}, still_worker, video_probe::SourceStamp}};
use image::RgbaImage;
use uuid::Uuid;

#[test]
fn still_worker_round_trip_in_temp() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let library = root.join("library");
    let data = root.join("data");
    fs::create_dir(&library).unwrap();
    fs::create_dir(&data).unwrap();
    fixtures::write_fixtures(&library);
    let exe = Path::new(env!("CARGO_BIN_EXE_ClipEX"));
    let cache = ProxyCache::new(&data).unwrap();
    let cancel = CancelToken::default();
    let (width, _) = fixtures::DIMENSIONS;
    assert!(width > 2048);
    for name in [fixtures::PSD, fixtures::EXR] {
        let source = library.join(name);
        let id = Uuid::new_v4();
        let stamp = SourceStamp::read(&source).unwrap();
        for (tier, expected) in [(StillTier::Thumb, (360, 16)), (StillTier::Display, (2048, 89))] {
            let path = still_worker::prepare_with_executable(exe, &cache, id, &source, stamp, tier, &cancel).unwrap();
            let invalid_exe = root.join("must-not-spawn.exe");
            let reopened = ProxyCache::new(&data).unwrap();
            assert_eq!(still_worker::prepare_with_executable(&invalid_exe, &reopened, id, &source, stamp, tier, &cancel), Ok(path.clone()));
            let parent = path.parent().unwrap();
            assert_eq!(parent.parent().unwrap(), data.join("cache/media_preview"));
            let filename = path.file_name().unwrap().to_str().unwrap();
            assert_eq!(&filename[62..64], parent.file_name().unwrap().to_str().unwrap());
            assert_eq!(&filename[64..], ".webp");
            let bytes = fs::read(&path).unwrap();
            assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WEBP"[..]));
            let image = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(image.dimensions(), expected);
            check_color(name, &image);
            if tier == StillTier::Thumb {
                fs::write(&path, b"not a WebP").unwrap();
                assert_eq!(still_worker::prepare_with_executable(&invalid_exe, &reopened, id, &source, stamp, tier, &cancel), Err(StillError::Unavailable));
                assert_eq!(still_worker::prepare_with_executable(exe, &cache, id, &source, stamp, tier, &cancel), Ok(path));
            }
        }
    }
    for (name, expected) in [
        (fixtures::OVERSIZED_PSD, StillError::TooLarge),
        (fixtures::OVERSIZED_EXR, StillError::TooLarge),
        (fixtures::TRUNCATED_PSD, StillError::Decode),
        (fixtures::TRUNCATED_EXR, StillError::Decode),
    ] {
        let source = library.join(name);
        assert!(source.metadata().unwrap().len() <= 1024);
        let start = Instant::now();
        assert_eq!(still_worker::prepare_with_executable(exe, &cache, Uuid::new_v4(), &source,
            SourceStamp::read(&source).unwrap(), StillTier::Display, &cancel), Err(expected), "{name}");
        assert!(start.elapsed() < Duration::from_secs(3), "header check was not immediate: {name}");
    }
    assert_eq!(fs::read_dir(&library).unwrap().count(), 6, "no writes by worker in library");
    // A returned child status means that Windows has already signaled process exit.
    for bucket in fs::read_dir(data.join("cache/media_preview")).unwrap() {
        for entry in fs::read_dir(bucket.unwrap().path()).unwrap() {
            assert!(!entry.unwrap().file_name().to_string_lossy().starts_with(".preview-"));
        }
    }
    if let Some(requested) = std::env::var_os("CLIPEX_STILL_FIXTURES_DIR") {
        let output = fs::canonicalize(requested).unwrap();
        let temp = fs::canonicalize(std::env::temp_dir()).unwrap();
        assert!(output.starts_with(&temp) && output != temp && fs::read_dir(&output).unwrap().next().is_none());
        fixtures::write_fixtures(&output);
    }
}

fn check_color(name: &str, image: &RgbaImage) {
    let at = |strip: u32| image.get_pixel((2 * strip + 1) * image.width() / 8, image.height() / 2).0;
    if name == fixtures::PSD {
        assert_eq!(at(0), [255, 0, 0, 255]);
        assert_eq!(at(2), [0, 0, 255, 255]);
    } else {
        let gray = at(0);
        let high = at(1);
        assert!((139..=142).contains(&gray[0]), "middle gray: {gray:?}");
        assert!((250..=253).contains(&high[0]), "highlight: {high:?}");
        assert_eq!(gray, [gray[0], gray[0], gray[0], 255]);
        assert_eq!(at(2), [0, 0, 0, 255]);
        assert_eq!(at(3), [0, 0, 0, 255]);
    }
}
