// 职责：验证持久探测、损坏源和有预算的预览缓存。
// 输入：临时索引、正常与截断的合成视频、轻量 MP4 缓存载荷。
// 输出：探测复用、扫描失败占位、LRU 和损坏缓存清理断言。
use super::{
    fixtures::{Library, DAMAGED, DIRECT},
    transport::cache_entries,
    PLAYBACK_TESTS,
};
use clipex_lib::{
    cancel::CancelToken,
    media::{
        proxy_cache::{CacheKind, ProxyCache, ProxyKey},
        video_probe::{probe_cached, probe_cached_with, SourceStamp},
    },
    models::{MediaType, ThumbStatus},
};
use std::{
    fs,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[test]
fn probe_persists_across_reopen_without_running_the_probe_again() {
    let _serial = PLAYBACK_TESTS.lock().unwrap();
    let lib = Library::new(&[DIRECT]);
    let id = lib.id(DIRECT);
    let path = lib.root.join(DIRECT);
    let stamp = SourceStamp::read(&path).unwrap();
    let cancel = CancelToken::new();
    let cache = ProxyCache::new(&lib.state.data_dir).unwrap();
    let original = probe_cached(&cache, id, &path, stamp, None, &cancel).unwrap();
    assert_eq!(original.video_codec, "h264");
    assert_eq!(original.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(cache_entries(&lib.state.data_dir, "json").len(), 1);
    drop(cache);
    let reopened = ProxyCache::new(&lib.state.data_dir).unwrap();
    let cached = probe_cached_with(&reopened, id, &path, stamp, &cancel, || {
        panic!("persisted probe hit must not launch FFprobe")
    })
    .unwrap();
    assert_eq!(original, cached);
}

#[test]
fn damaged_mp4_is_indexed_with_failed_thumbnail_but_rejected_by_preview_probe() {
    let _serial = PLAYBACK_TESTS.lock().unwrap();
    let lib = Library::new(&[DIRECT, DAMAGED]);
    assert!(lib.scan.complete);
    assert!(lib.scan.ffmpeg_available);
    assert_eq!(lib.scan.indexed, 2);
    assert_eq!(lib.scan.thumbs_failed, 1);
    let id = lib.id(DAMAGED);
    let asset = lib
        .state
        .db
        .resolve_asset_path(&id.to_string(), &lib.state.data_dir)
        .unwrap();
    assert_eq!(asset.card.media_type, Some(MediaType::Video));
    assert_eq!(asset.card.thumb_status, Some(ThumbStatus::Failed));
    assert!(asset.thumb_abs_path.is_none());
    let path = lib.root.join(DAMAGED);
    assert_eq!(&fs::read(&path).unwrap()[4..8], b"ftyp");
    let stamp = SourceStamp::read(&path).unwrap();
    let cache = ProxyCache::new(&lib.state.data_dir).unwrap();
    assert!(probe_cached(&cache, id, &path, stamp, None, &CancelToken::new()).is_none());
    assert!(cache_entries(&lib.state.data_dir, "json").is_empty());
}

#[test]
fn cache_evicts_least_recently_used_and_removes_corrupted_magic() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("original.mp4");
    fs::write(&source, b"source identity only").unwrap();
    let stamp = SourceStamp::read(&source).unwrap();
    let asset = Uuid::new_v4();
    let [a, b, c] = [0, 1, 2].map(|variant| ProxyKey::new(asset, stamp, CacheKind::Mp4, variant));
    // Cache admission checks the leading MP4 signature; the transport test uses real MP4 data.
    let mp4 = b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isommp42";
    let staging = ProxyCache::new(temp.path()).unwrap();
    let a_path = staging.store(&a, mp4).unwrap();
    let b_path = staging.store(&b, mp4).unwrap();
    let pair_size = |path: &std::path::Path| {
        fs::metadata(path).unwrap().len()
            + fs::metadata(path.with_extension("mp4.meta")).unwrap().len()
    };
    let budget = pair_size(&a_path) + pair_size(&b_path);
    let cache = ProxyCache::with_budget(temp.path(), budget).unwrap();
    assert_eq!(cache_entries(temp.path(), "mp4").len(), 2);
    let now = SystemTime::now();
    for (path, age) in [(&a_path, 120), (&b_path, 60)] {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(now - Duration::from_secs(age))
            .unwrap();
    }
    assert_eq!(cache.hit(&a), Some(a_path.clone()));
    let c_path = cache.store(&c, mp4).unwrap();
    assert!(!b_path.exists(), "reading A makes B the LRU victim");
    assert!(!b_path.with_extension("mp4.meta").exists());
    assert_eq!(cache.hit(&a), Some(a_path.clone()));
    assert_eq!(cache.hit(&c), Some(c_path.clone()));
    assert_eq!(pair_size(&a_path) + pair_size(&c_path), budget);
    let mut corrupted = *mp4;
    corrupted[4..8].copy_from_slice(b"junk");
    fs::write(&c_path, corrupted).unwrap();
    assert!(cache.hit(&c).is_none());
    assert!(
        !c_path.exists(),
        "bad magic must not survive as a cache entry"
    );
    assert!(!c_path.with_extension("mp4.meta").exists());
    assert_eq!(cache_entries(temp.path(), "mp4").len(), 1);
}
