// 职责：验证通知快速落库、版本保护、占用分类及后续补齐。
// 输入：临时挂载、合成图片及本地 FFmpeg 生成的 WAV。
// 输出：稳定 UUID、共享读取、波形及 SQLite CAS 断言。
use super::*;
use crate::{
    cancel::CancelToken,
    media::{
        enrichment_work::{self, Outcome},
        probe::{MediaTools, ProbeResult},
    },
};

fn fixture() -> (tempfile::TempDir, AppState, std::path::PathBuf, String) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let library = base.join("library");
    fs::create_dir(&library).unwrap();
    let state = AppState::open(base.join("data"), None).unwrap();
    let root = state.db.add_root(&library, &state.data_dir).unwrap();
    (temp, state, library, root.root_id)
}

fn ready(outcome: Outcome) -> MediaMetadataUpdate {
    match outcome {
        Outcome::Published(event) => {
            assert_eq!(event.thumb_status, ThumbStatus::Ready);
            event
        }
        _ => panic!("expected ready publication"),
    }
}

#[test]
fn final_rename_indexes_once_and_retries_identity_while_scan_lock_is_held() {
    let (_temp, state, library, root_id) = fixture();
    let final_path = library.join("cover.png");
    let staged = library.join("cover.png.part");
    image::RgbImage::from_pixel(16, 8, image::Rgb([20, 80, 140]))
        .save_with_format(&staged, image::ImageFormat::Png)
        .unwrap();
    assert!(index(&state, &staged).unwrap().is_none());
    fs::rename(&staged, &final_path).unwrap();
    let slot = state.scan_slot.lock().unwrap();
    assert_eq!(index(&state, &final_path).err(), Some(Retry::Busy));
    drop(slot);
    let first = index(&state, &final_path).unwrap().unwrap();
    assert!(first.inserted);
    assert_eq!(
        (first.root_id, first.thumb_status),
        (root_id, ThumbStatus::Pending)
    );
    assert!(index(&state, &final_path).unwrap().is_none());
    let slot = state.scan_slot.lock().unwrap();
    assert!(matches!(
        enrichment_work::run(&state, &first.asset_id, &CancelToken::new()),
        Outcome::Busy
    ));
    drop(slot);
    let event = ready(enrichment_work::run(
        &state,
        &first.asset_id,
        &CancelToken::new(),
    ));
    assert_eq!(event.asset_id, first.asset_id);
    assert_eq!((event.width, event.height), (Some(16), Some(8)));
    let resolved = state
        .db
        .resolve_asset_path(&first.asset_id, &state.data_dir)
        .unwrap();
    assert!(resolved.thumb_abs_path.is_some());
    assert!(matches!(
        enrichment_work::run(&state, &first.asset_id, &CancelToken::new()),
        Outcome::Absent
    ));
}

#[test]
fn editor_pause_allows_notification_indexing_and_bounded_enrichment() {
    let (_temp, state, library, _) = fixture();
    let path = library.join("cover.png");
    image::RgbImage::new(4, 2).save(&path).unwrap();
    state
        .guard
        .observe_editor_for_test("Adobe Premiere Pro.exe");
    assert!(state.guard.status().background_paused);
    assert!(state.guard.begin_work().is_err());
    let event = index(&state, &path).unwrap().unwrap();
    assert!(event.inserted);
    assert_eq!(event.thumb_status, ThumbStatus::Pending);
    let updated = ready(enrichment_work::run(
        &state,
        &event.asset_id,
        &CancelToken::new(),
    ));
    assert_eq!(updated.asset_id, event.asset_id);
}

#[cfg(windows)]
#[test]
fn read_write_shared_writer_is_compatible_but_exclusive_writer_reports_locked() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_temp, state, library, _) = fixture();
    let path = library.join("cover.png");
    image::RgbImage::new(4, 2).save(&path).unwrap();
    let id = index(&state, &path).unwrap().unwrap().asset_id;
    let exclusive = fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(matches!(
        enrichment_work::run(&state, &id, &CancelToken::new()),
        Outcome::Locked
    ));
    drop(exclusive);
    let _writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
    assert_eq!(
        ready(enrichment_work::run(&state, &id, &CancelToken::new())).asset_id,
        id
    );
}

#[test]
fn bad_media_is_terminal_and_detached_location_cannot_be_published() {
    let (_temp, state, library, root_id) = fixture();
    let path = library.join("bad.png");
    fs::write(&path, b"bad PNG payload").unwrap();
    let id = index(&state, &path).unwrap().unwrap().asset_id;
    let cancel = CancelToken::new();
    match enrichment_work::run(&state, &id, &cancel) {
        Outcome::Published(event) => assert_eq!(event.thumb_status, ThumbStatus::Failed),
        _ => panic!("bad media must not be retried as a lock"),
    }
    let path = library.join("detached.png");
    image::RgbImage::new(4, 2).save(&path).unwrap();
    let id = index(&state, &path).unwrap().unwrap().asset_id;
    let work = state.db.work_for_enrichment(&id).unwrap().unwrap();
    let digest = super::super::fingerprint::fingerprint(&path, work.stamp)
        .unwrap()
        .0;
    state.db.detach_root(&root_id).unwrap();
    let probe = ProbeResult {
        width: Some(4),
        height: Some(2),
        duration_ms: None,
        video_codec: None,
        thumb_status: ThumbStatus::Ready,
        thumb_rel_path: None,
    };
    assert!(!state
        .db
        .commit_enrichment(work, digest, probe, cancel)
        .unwrap());
    assert!(state.db.work_for_enrichment(&id).unwrap().is_none());
}

#[test]
fn wav_gets_waveform_and_duration_on_same_uuid() {
    let (_temp, state, library, _) = fixture();
    let cancel = CancelToken::new();
    let sidecar = state.sidecar_dir.as_deref();
    let (Some(ffmpeg), Some(_)) = (
        MediaTools::discover_ffmpeg(sidecar, &cancel),
        MediaTools::discover_ffprobe(sidecar, &cancel),
    ) else {
        eprintln!("ffmpeg and ffprobe are required for the real waveform test");
        return;
    };
    let audio = library.join("tone.wav");
    let output = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
        .args(["sine=frequency=440:duration=1", "-c:a", "pcm_s16le"])
        .arg(&audio)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let id = index(&state, &audio).unwrap().unwrap().asset_id;
    let event = ready(enrichment_work::run(&state, &id, &cancel));
    assert_eq!(event.asset_id, id);
    assert_eq!(event.duration_ms, Some(1000));
    let stored = state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    assert_eq!(stored.card.duration_ms, event.duration_ms);
    let cache = fs::read(stored.thumb_abs_path.unwrap()).unwrap();
    assert_eq!(
        image::guess_format(&cache).unwrap(),
        image::ImageFormat::WebP
    );
}
