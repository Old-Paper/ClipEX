// 职责：验证预览缓存的类型签名、分桶、持久 LRU 和阶段字节预算。
// 输入：合成文件、受限缓存预算及故意损坏的条目。
// 输出：无需 FFmpeg 即可复现的缓存契约断言。
use std::time::Duration;

use super::*;

const MP4: [u8; 16] = *b"\0\0\0\x10ftypisom\0\0\0\0";
const WEBP: [u8; 16] = *b"RIFF\x08\0\0\0WEBPVP8 ";

#[test]
fn rejects_wrong_magic_at_write_and_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("source.mov");
    fs::write(&original, "source").unwrap();
    let stamp = SourceStamp::read(&original).unwrap();
    let asset = Uuid::new_v4();
    let cache = ProxyCache::new(dir.path()).unwrap();
    let mp4 = ProxyKey::new(asset, stamp, CacheKind::Mp4, 0);
    let webp = ProxyKey::new(asset, stamp, CacheKind::WebP, 1);
    assert!(cache.store(&mp4, &WEBP).is_err());
    assert!(cache.store(&webp, &MP4).is_err());
    let movie = cache.store(&mp4, &MP4).unwrap();
    let frame = cache.store(&webp, &WEBP).unwrap();
    assert_eq!(
        movie.parent().unwrap().file_name().unwrap(),
        mp4.shard().as_str()
    );
    assert_eq!(movie.file_name().unwrap(), mp4.filename().as_str());
    fs::write(&frame, b"broken").unwrap();
    let reopened = ProxyCache::new(dir.path()).unwrap();
    assert_eq!(reopened.hit(&mp4), Some(movie));
    assert_eq!(reopened.hit(&webp), None);
    assert!(!frame.exists());
    assert!(!meta::sidecar(&frame).exists());
}

#[test]
fn records_explicit_media_index_and_removes_orphans() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("source.mp4");
    fs::write(&original, "source").unwrap();
    let stamp = SourceStamp::read(&original).unwrap();
    let cache = ProxyCache::new(dir.path()).unwrap();
    let asset = Uuid::new_v4();
    let key = |variant| ProxyKey::new(asset, stamp, CacheKind::Mp4, variant);

    let movie = cache.store(&key(0), &MP4).unwrap();
    let metadata = meta::sidecar(&movie);
    let mut row: serde_json::Value = serde_json::from_slice(&fs::read(&metadata).unwrap()).unwrap();
    assert_eq!(row["mime"], "video/mp4");
    assert_eq!(row["byte_size"], MP4.len());
    assert_eq!(row["source"]["file_size"], stamp.file_size);
    assert_eq!(row["source"]["mtime_ms"], stamp.mtime_ms);
    assert_eq!(row["generator_version"], GENERATOR_VERSION);
    row["source"]["mtime_ms"] = (stamp.mtime_ms - 1).into();
    fs::write(&metadata, serde_json::to_vec(&row).unwrap()).unwrap();
    assert!(cache.hit(&key(0)).is_none());
    assert!(!movie.exists());
    assert!(!metadata.exists());

    let missing_payload = cache.store(&key(1), &MP4).unwrap();
    let missing_sidecar = cache.store(&key(2), &MP4).unwrap();
    fs::remove_file(&missing_payload).unwrap();
    fs::remove_file(meta::sidecar(&missing_sidecar)).unwrap();
    ProxyCache::new(dir.path()).unwrap();
    assert!(!meta::sidecar(&missing_payload).exists());
    assert!(!missing_sidecar.exists());
}

#[test]
fn reserves_staging_bytes_and_evicts_least_recently_used() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("source.mp4");
    fs::write(&original, "source").unwrap();
    let stamp = SourceStamp::read(&original).unwrap();
    let asset = Uuid::new_v4();
    let key = |variant| ProxyKey::new(asset, stamp, CacheKind::Mp4, variant);
    let pair_bytes =
        MP4.len() as u64 + meta::encode(&key(0), MP4.len() as u64).unwrap().len() as u64;
    let cache = ProxyCache::with_budget(dir.path(), 2 * pair_bytes).unwrap();
    let first = cache.store(&key(0), &MP4).unwrap();
    let second = cache.store(&key(1), &MP4).unwrap();
    for path in [&first, &second] {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(10)))
            .unwrap();
    }
    assert_eq!(cache.hit(&key(0)), Some(first.clone()));
    let mut stage = cache.stage(&key(2), 16).unwrap();
    assert!(first.exists());
    assert!(!second.exists());
    assert!(stage.write_all(&[0; 17]).is_err());
    stage.write_all(&MP4).unwrap();
    assert!(cache.stage(&key(3), 17).is_err());
    assert!(cache.publish(&key(2), stage).unwrap().exists());
}
