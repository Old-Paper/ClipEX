// 职责：验证直存归档、来源、并发、取消与素材 ID 的保持。
// 输入：临时 SQLite、合成媒体、可选的无效私有媒体引擎配置。
// 输出：落盘、元数据降级和任务状态断言。
use std::{fs, path::PathBuf};

use super::super::jobs::Limits;
use super::*;

#[path = "browser_direct_duplicate.rs"]
mod duplicate;
use crate::models::{LicenseStatus, MediaType, ThumbStatus};

fn fixture() -> (tempfile::TempDir, AppState, PathBuf, PortalDestination) {
    fixture_with_engine_config(None)
}

fn fixture_with_engine_config(config: Option<&[u8]>) -> (tempfile::TempDir, AppState, PathBuf, PortalDestination) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let library = base.join("library");
    fs::create_dir(&library).unwrap();
    let data = base.join("data");
    if let Some(config) = config {
        fs::create_dir(&data).unwrap();
        fs::write(data.join("media-engine.json"), config).unwrap();
    }
    let state = AppState::open(data, None).unwrap();
    let root = state.db.add_root(&library, &state.data_dir).unwrap();
    let target = PortalDestination {
        root_id: root.root_id,
        rel_dir: String::new(),
    };
    (temp, state, library, target)
}

fn wav() -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend(16036u32.to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data");
    out.extend(16000u32.to_le_bytes());
    for t in 0..8000 {
        out.extend((if t % 16 < 8 { 3000i16 } else { -3000i16 }).to_le_bytes());
    }
    out
}

fn stage(
    state: &AppState,
    target: PortalDestination,
    cancel: &CancelToken,
) -> Result<(String, PathBuf), IpcError> {
    let outcome = stage_content(state, target, SOURCE, &wav(), true, cancel)?;
    let sniffed::FileOutcome::Saved((id, _, path)) = outcome else {
        panic!("expected new publication, got {outcome:?}");
    };
    Ok((id, path))
}

const SOURCE: &str = "https://www.myinstants.com/instant/fixture/?private=token#detail";

fn stage_content(
    state: &AppState,
    target: PortalDestination,
    source: &str,
    bytes: &[u8],
    deduplicate: bool,
    cancel: &CancelToken,
) -> Result<sniffed::FileOutcome, IpcError> {
    // Production closes the writer before the read-only Windows sharing lock is acquired.
    let staged = tempfile::NamedTempFile::new_in(&state.data_dir)
        .unwrap()
        .into_temp_path();
    fs::write(&staged, bytes).unwrap();
    file(
        state,
        &staged,
        "NUL.wav",
        &Url::parse(source).unwrap(),
        target,
        transport::Downloaded {
            extension: ".wav",
            media_type: MediaType::Audio,
        },
        deduplicate,
        cancel,
    )
}

#[test]
fn filing_uses_selected_folder_does_not_overwrite_and_records_only_source() {
    let (_temp, state, library, mut target) = fixture();
    let dir = library.join("selected");
    fs::create_dir(&dir).unwrap();
    target.rel_dir = "selected".into();
    let original = dir.join("media_NUL.wav");
    fs::write(&original, b"original").unwrap();
    let (id, path) = stage(&state, target, &CancelToken::new()).unwrap();
    assert_ne!(path, original);
    assert_eq!(path.parent(), Some(dir.as_path()));
    assert_eq!(fs::read(original).unwrap(), b"original");
    assert_eq!(fs::read(&path).unwrap(), wav());
    let indexed = state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    assert_eq!(indexed.card.asset_id, id);
    let rights = state.db.get_asset_rights(&id).unwrap().unwrap();
    assert_eq!(
        rights.source_url,
        "https://www.myinstants.com/instant/fixture/"
    );
    assert_eq!(rights.license_status, LicenseStatus::Unverified);
    assert!(rights.author_name.is_empty() && rights.certificate_text.is_empty());
    assert!(state.db.list_tags().unwrap().is_empty());
}

#[test]
fn committed_pinterest_jpeg_enters_guarded_enrichment_without_a_watcher() {
    let (_temp, state, library, mut target) = fixture();
    fs::create_dir(library.join("Saved")).unwrap();
    target.rel_dir = "Saved".into();
    let staged = tempfile::NamedTempFile::new_in(&state.data_dir)
        .unwrap()
        .into_temp_path();
    image::RgbImage::from_pixel(320, 240, image::Rgb([20, 80, 140]))
        .save_with_format(&staged, image::ImageFormat::Jpeg)
        .unwrap();
    let source_bytes = fs::read(&staged).unwrap();
    let cancel = CancelToken::new();
    let page = Url::parse("https://www.pinterest.com/").unwrap();
    let save = || {
        fs::write(&staged, &source_bytes).unwrap();
        file(
            &state,
            &staged,
            "1234567890abcdef1234567890abcdef.jpg",
            &page,
            target.clone(),
            transport::Downloaded {
                extension: ".jpg",
                media_type: MediaType::Image,
            },
            true,
            &cancel,
        )
        .unwrap()
    };
    let sniffed::FileOutcome::Saved((id, _, path)) = save() else {
        panic!("expected a new JPEG publication");
    };
    assert_eq!(fs::read(path).unwrap(), source_bytes);
    assert_eq!(state.enrichment.status().queued, 1);
    let update = state.enrichment.run_one_for_test(&state).unwrap();
    assert_eq!(update.asset_id, id);
    assert_eq!((update.width, update.height), (Some(320), Some(240)));
    assert_eq!(update.thumb_status, ThumbStatus::Ready);
    let indexed = state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    assert!(indexed.thumb_abs_path.is_some_and(|p| Path::new(&p).is_file()));

    assert!(matches!(save(), sniffed::FileOutcome::Duplicate(existing) if existing == id));
    assert_eq!(state.enrichment.status().queued, 0);
    // If a delayed filesystem notice enqueued the same row, the DB pending gate
    // makes it a no-op before any file read/guard/probe or thumbnail replacement.
    state.enrichment.enqueue(id.clone());
    assert!(state.enrichment.run_one_for_test(&state).is_none());
    let after = state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    assert_eq!(after.card.thumb_rel_path, indexed.card.thumb_rel_path);
}

#[test]
fn cancelled_or_missing_target_never_publishes() {
    let (_temp, state, library, target) = fixture();
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        stage(&state, target.clone(), &cancel).unwrap_err().code,
        "sniffer_stale"
    );
    for rel_dir in ["missing", "../outside", "NUL", "file:stream"] {
        let mut target = target.clone();
        target.rel_dir = rel_dir.into();
        assert_eq!(
            stage(&state, target, &CancelToken::new()).unwrap_err().code,
            "sniffer_no_target"
        );
    }
    assert_eq!(fs::read_dir(library).unwrap().count(), 0);
}

#[test]
fn filename_removes_traversal_and_distinguishes_windows_device_names() {
    for raw in [
        "../evil.mp3",
        "..\\evil.mp3",
        "bad:*?|<>.png",
        "   ",
        "NUL.mp3",
        "foo..bar.mp4",
    ] {
        let result = stem(raw);
        assert!(name(&result).is_ok(), "{result}");
        assert!(!result.contains(".."));
    }
    assert_eq!(stem("海浪.MP3"), "海浪");
}

#[test]
fn archive_succeeds_even_when_probe_tools_are_absent() {
    let (_temp, state, _library, target) = fixture_with_engine_config(Some(b"invalid config"));
    let (id, path) = stage(&state, target, &CancelToken::new()).unwrap();
    let update = state.enrichment.run_one_for_test(&state).unwrap();
    assert_eq!(update.asset_id, id);
    assert_eq!(update.thumb_status, ThumbStatus::Failed);
    let indexed = state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    assert_eq!(indexed.card.asset_id, id);
    assert_eq!(indexed.card.thumb_status, Some(ThumbStatus::Failed));
    assert!(indexed.card.duration_ms.is_none() && indexed.card.thumb_rel_path.is_none());
    assert_eq!(fs::read(path).unwrap(), wav());
}

#[test]
fn admission_is_shared_and_releases_after_drop() {
    let limits = Limits::default();
    let reserved: Vec<_> = (0..32).map(|_| limits.admit().unwrap()).collect();
    assert_eq!(limits.admit().unwrap_err().code, "sniffer_busy");
    drop(reserved);
    assert!(limits.admit().is_ok());
}
