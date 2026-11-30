// 职责：在 Windows 实测合成媒体的专业规格、LUFS 与持久化缓存。
// 输入：PATH 中的真实 FFmpeg、隔离临时目录和离线合成样本。
// 输出：规格、缓存命中、头部读取、原件不变和子进程回收的断言。
#![cfg(windows)]

#[path = "support/specs_fixtures.rs"]
mod fixtures;
#[path = "support/still_fixtures.rs"]
mod still;

use clipex_lib::{
    cancel::CancelToken,
    media::{
        proxy_cache::ProxyCache,
        scan_root,
        specs::{get_asset_media_specs, get_asset_media_specs_with},
        video_probe::{probe_cached_with, SourceStamp, VideoProbe},
    },
    models::AssetCardQuery,
    state::AppState,
};
use serde_json::Value;
use std::{collections::BTreeMap, ffi::OsString, fs, path::Path};
use sysinfo::{Pid, ProcessesToUpdate, System};
use uuid::Uuid;

const LOUD: &str = "loud.wav";
const QUIET: &str = "quiet.wav";
const SILENT: &str = "silent.wav";
const VIDEO: &str = "video.mp4";
const PNG: &str = "alpha.png";
const HEADER: &str = "only-header.png";
const DAMAGED: &str = "damaged.png";

#[test]
fn real_specs_loudness_and_read_only_persistent_cache() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("media");
    fs::create_dir(&root).unwrap();
    fixtures::make_samples(&root);
    let before = snapshot(&root);

    let state = AppState::open(base.join("app"), None).unwrap();
    let mount = state.db.add_root(&root, &state.data_dir).unwrap();
    let cancel = CancelToken::new();
    assert!(
        scan_root(&state, &mount.root_id, false, &cancel)
            .unwrap()
            .complete
    );
    let ids: BTreeMap<_, _> = state
        .db
        .list_asset_cards(AssetCardQuery {
            limit: 30,
            ..Default::default()
        })
        .unwrap()
        .items
        .into_iter()
        .map(|card| (card.file_name.unwrap(), card.asset_id))
        .collect();
    let cache = ProxyCache::new(&state.data_dir).unwrap();
    let probe = |name: &str| -> Value {
        serde_json::to_value(
            get_asset_media_specs(&state.db, &state.data_dir, &cache, None, &ids[name])
                .unwrap_or_else(|error| panic!("{name}: {error}")),
        )
        .unwrap()
    };
    let no_tools = |cache: &ProxyCache, name: &str| {
        get_asset_media_specs_with(&state.db, &state.data_dir, cache, None, &ids[name], false)
    };
    assert!(
        no_tools(&cache, LOUD).is_err(),
        "a scan must not produce specs"
    );
    let loud = probe(LOUD);
    let quiet = probe(QUIET);
    for spec in [&loud, &quiet] {
        assert_eq!(spec["kind"], "audio");
        assert_eq!(spec["container"], "wav");
        assert_eq!(spec["audioCodec"], "pcm_s16le");
        assert_eq!(spec["sampleRate"], 48_000);
        assert_eq!(spec["channels"], 2);
        assert_eq!(spec["bitDepth"], 16);
        assert_eq!(spec["bitrate"], 1_536_000);
        assert_eq!(spec["lossless"], true);
        assert_eq!(spec["durationMs"], 2_000);
    }
    let loud_lufs = loud["integratedLufs"].as_f64().unwrap();
    let quiet_lufs = quiet["integratedLufs"].as_f64().unwrap();
    println!(
        "measured LUFS loud={loud_lufs:.2}, quiet={quiet_lufs:.2}, delta={:.2}",
        loud_lufs - quiet_lufs
    );
    assert!((loud_lufs + 6.0).abs() < 1.0, "{loud_lufs}");
    assert!((quiet_lufs + 26.0).abs() < 1.0, "{quiet_lufs}");
    assert!((loud_lufs - quiet_lufs - 20.0).abs() < 0.25);
    let silent = probe(SILENT);
    assert!(silent["integratedLufs"].is_null());

    let video_path = root.join(VIDEO);
    let video_id = Uuid::parse_str(&ids[VIDEO]).unwrap();
    let stamp = SourceStamp::read(&video_path).unwrap();
    let seeded = VideoProbe::from_tool_json(
        br#"{
        "streams":[{"index":0,"codec_type":"video","codec_name":"h264",
        "pix_fmt":"yuv420p","width":160,"height":90,"avg_frame_rate":"24000/1001"}],
        "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"2.0",
        "tags":{"major_brand":"isom"}}}"#,
    )
    .unwrap();
    assert_eq!(
        probe_cached_with(&cache, video_id, &video_path, stamp, &cancel, || Some(
            seeded.clone()
        )),
        Some(seeded)
    );
    let video = probe(VIDEO);
    assert_eq!(video["kind"], "video");
    assert_eq!(video["videoCodec"], "h264");
    assert_eq!(video["width"], 160);
    assert_eq!(video["height"], 90);
    assert_eq!(video["aspectRatio"], "16:9");
    // Actual encoded FPS is 25. The seeded cached 11-A value proves reuse, not a fresh video probe.
    assert!((video["fps"].as_f64().unwrap() - 24_000.0 / 1_001.0).abs() < 0.001);
    assert!(video["audio"].is_null());

    for (name, kind, width, height, depth, alpha) in [
        (PNG, "image", 16, 16, 8, true),
        (HEADER, "image", 16, 16, 8, true),
        (
            still::PSD,
            "psd",
            still::DIMENSIONS.0,
            still::DIMENSIONS.1,
            8,
            false,
        ),
        (
            still::EXR,
            "exr",
            still::DIMENSIONS.0,
            still::DIMENSIONS.1,
            32,
            false,
        ),
    ] {
        let spec = serde_json::to_value(no_tools(&cache, name).unwrap()).unwrap();
        assert_eq!(spec["kind"], kind, "{name}");
        assert_eq!(spec["width"], width, "{name}");
        assert_eq!(spec["height"], height, "{name}");
        assert_eq!(spec["bitDepth"], depth, "{name}");
        assert_eq!(spec["hasAlpha"], alpha, "{name}");
    }
    assert!(
        image::open(root.join(HEADER)).is_err(),
        "no pixel data exists"
    );
    for name in [DAMAGED, still::TRUNCATED_EXR] {
        let value = no_tools(&cache, name).map(|spec| serde_json::to_value(spec).unwrap());
        assert!(
            value.is_err() || value.unwrap()["kind"] == "other",
            "{name}"
        );
    }
    drop(cache);
    let reopened = ProxyCache::new(&state.data_dir).unwrap();
    for (name, expected) in [
        (LOUD, loud),
        (QUIET, quiet),
        (SILENT, silent),
        (VIDEO, video),
    ] {
        assert_eq!(
            serde_json::to_value(no_tools(&reopened, name).unwrap()).unwrap(),
            expected
        );
    }
    assert_eq!(
        snapshot(&root),
        before,
        "all original bytes and mtimes must remain unchanged"
    );
    assert_no_tool_children();
    drop(reopened);
    drop(state);
    temp.close().unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<OsString, (Vec<u8>, std::time::SystemTime)> {
    fs::read_dir(root)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name(),
                (
                    fs::read(entry.path()).unwrap(),
                    entry.metadata().unwrap().modified().unwrap(),
                ),
            )
        })
        .collect()
}

fn assert_no_tool_children() {
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All, true);
    let parent = Pid::from_u32(std::process::id());
    for process in system.processes().values() {
        if process.parent() == Some(parent) {
            let name = process.name().to_string_lossy().to_ascii_lowercase();
            assert!(
                !matches!(name.as_str(), "ffmpeg.exe" | "ffprobe.exe"),
                "leaked: {} ({name})",
                process.pid()
            );
        }
    }
}
