// 职责：验证最终改名、重试及归档后同 UUID 的元数据补全。
// 输入：临时库、确定性替代探测器及本地 FFmpeg 生成的 WAV。
// 输出：文件锁、事件、波形缓存和持久元数据断言。
use super::*;
use crate::{
    models::{PortalArchiveRequest, PortalDestination},
    portal::{
        filing::{FilingService, Ingest},
        sites,
        transfer::{FinishedDownload, PageMetadata},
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

#[test]
fn final_rename_indexes_once_and_enriches_existing_uuid() {
    let (_temp, state, library, root_id) = fixture();
    let staged = library.join("sound.wav.part");
    let final_path = library.join("sound.wav");
    fs::write(&staged, b"synthetic audio").unwrap();
    let never = |_: &Path, _: &str, _: MediaType, _: &str, _: &CancelToken| panic!();
    assert!(index_with(&state, &staged, never).unwrap().is_none());
    fs::rename(&staged, &final_path).unwrap();
    let slot = state.scan_slot.lock().unwrap();
    assert_eq!(
        index_with(&state, &final_path, never).err(),
        Some(Retry::Busy)
    );
    drop(slot);
    #[cfg(windows)]
    {
        let writer = fs::OpenOptions::new()
            .write(true)
            .open(&final_path)
            .unwrap();
        assert_eq!(
            index_with(&state, &final_path, never).err(),
            Some(Retry::File)
        );
        drop(writer);
    }

    let fake = |duration_ms, thumb_status| ProbeResult {
        width: None,
        height: None,
        duration_ms,
        video_codec: None,
        thumb_status,
        thumb_rel_path: None,
    };
    let (first, retry) = index_with(&state, &final_path, |_, _, _, _, _| {
        fake(Some(1200), ThumbStatus::Failed)
    })
    .unwrap()
    .unwrap();
    assert!(first.inserted && retry);
    assert_eq!(first.thumb_status, ThumbStatus::Pending);
    assert_eq!((first.root_id, first.duration_ms), (root_id, Some(1200)));
    let (second, retry) = index_with(&state, &final_path, |_, id, _, _, _| {
        assert_eq!(first.asset_id, id);
        let mut ready = fake(None, ThumbStatus::Ready);
        ready.thumb_rel_path = Some(super::super::probe::thumbnail_rel_path(id));
        ready
    })
    .unwrap()
    .unwrap();
    assert!(!second.inserted && !retry);
    assert_eq!(second.duration_ms, Some(1200));
    assert_eq!(second.thumb_status, ThumbStatus::Ready);
    assert!(second.thumb_rel_path.is_some());
    assert!(index_with(&state, &final_path, never).unwrap().is_none());
    fs::write(&final_path, b"replacement media").unwrap();
    assert!(index_with(&state, &final_path, never).unwrap().is_none());
}

#[test]
fn archived_audio_gets_waveform_and_duration_on_same_uuid() {
    let (_temp, state, _library, root_id) = fixture();
    let cancel = CancelToken::new();
    let sidecar = state.sidecar_dir.as_deref();
    let (Some(ffmpeg), Some(_)) = (
        MediaTools::discover_ffmpeg(sidecar, &cancel),
        MediaTools::discover_ffprobe(sidecar, &cancel),
    ) else {
        eprintln!("ffmpeg and ffprobe are required for the real waveform test");
        return;
    };
    let staged = state.data_dir.join("staged.wav");
    let output = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
        .args(["sine=frequency=440:duration=1", "-c:a", "pcm_s16le"])
        .arg(&staged)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut filing = FilingService::default();
    let download = FinishedDownload {
        site: sites::normalize_builtin("pixabay").unwrap(),
        page_url: "https://pixabay.com/sound-effects/fixture-248192/".into(),
        suggested_name: "fixture.wav".into(),
        path: staged,
        metadata: PageMetadata::default(),
        mock: false,
    };
    assert!(matches!(
        filing.ingest(&state, download).unwrap(),
        Ingest::Queued(_)
    ));
    let item = filing.views().remove(0);
    let id = filing
        .archive(
            &state,
            PortalArchiveRequest {
                id: item.id,
                stem: item.stem,
                destination: PortalDestination {
                    root_id,
                    rel_dir: String::new(),
                },
                tags: item.tags,
                author_name: item.author_name,
                license_status: item.license_status,
                license_label: item.license_label,
            },
        )
        .unwrap();
    let lookup = || state.db.resolve_asset_path(&id, &state.data_dir).unwrap();
    let pending = lookup();
    assert_eq!(pending.card.thumb_status, Some(ThumbStatus::Pending));
    let (event, retry) = index(&state, Path::new(&pending.abs_path))
        .unwrap()
        .unwrap();
    assert!(!event.inserted && !retry);
    assert_eq!(event.asset_id, id);
    assert_eq!(event.duration_ms, Some(1000));
    assert_eq!(event.thumb_status, ThumbStatus::Ready);
    let ready = lookup();
    assert_eq!(ready.card.asset_id, id);
    assert_eq!(ready.card.duration_ms, event.duration_ms);
    assert_eq!(ready.card.thumb_status, Some(event.thumb_status));
    let cache = fs::read(ready.thumb_abs_path.unwrap()).unwrap();
    assert_eq!(
        image::guess_format(&cache).unwrap(),
        image::ImageFormat::WebP
    );
}
