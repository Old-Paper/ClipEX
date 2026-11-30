// 职责：用两个真实离线镜像根验证 Rust 聚合、脱敏和终态清除。
// 输入：显式选择的 Rclone 和桌面入口、临时库/源目录/加密 alias。
// 输出：最新快照、主窗口事件契约和多根单调计数断言。
use std::{fs, sync::{Arc, Mutex}, time::{Duration, Instant}};

use super::{Fixture, LIB, ROOT, SECOND};
use crate::{
    models::{SyncPhase, SyncProgress, SyncProgressPhase},
    sync::engine::Slot,
};

#[test]
fn real_mirror_aggregates_roots_and_clears_latest_snapshot() {
    if std::env::var_os("CLIPEX_TEST_STATS_RELAY").is_none() {
        return;
    }
    let Some(mut f) = Fixture::new() else { return };
    let engine = f.engine(&f.app);
    let events = Arc::new(Mutex::new(Vec::new()));
    let delivered = Arc::clone(&events);
    engine.set_progress_sink(Arc::new(move |value| {
        delivered.lock().unwrap().push((Instant::now(), value));
    }));
    let first = f.local.join("Secret Source α");
    let second = f.local.join("Secret Source β");
    let bytes = vec![0x9b; 2 * 1024 * 1024];
    for root in [&first, &second] {
        fs::create_dir(root).unwrap();
        for index in 0..8 {
            fs::write(root.join(format!("Sensitive Filename {index}.png")), &bytes).unwrap();
        }
    }
    let plan = f.plan(&[(ROOT, &first), (SECOND, &second)]).unwrap();
    let lease = engine.reserve(Slot::Transfer, f.cancel.clone()).unwrap();
    engine.phase(SyncPhase::BackupMedia);
    f.provider = f.provider.with_reporter(engine.reporter());
    f.provider.backup_mirrors(LIB, &plan, &f.cancel).unwrap();
    let latest = engine.status().progress.unwrap();
    assert_eq!(latest.phase, SyncProgressPhase::SyncMedia);
    assert_eq!((latest.root_index, latest.root_total), (2, 2));
    assert_eq!((latest.done_files, latest.total_files), (16, 16));
    assert_eq!((latest.done_bytes, latest.total_bytes), (16 * bytes.len() as u64, 16 * bytes.len() as u64));
    assert_eq!(latest.percent, Some(100));
    for root in [&first, &second] {
        let dest = f.remote.join(root.file_name().unwrap());
        assert_eq!(fs::read_dir(dest).unwrap().count(), 8);
    }
    lease.finish(Ok(())).unwrap();
    assert_eq!(engine.status().progress, None);
    let events = events.lock().unwrap();
    assert_eq!(events.last().unwrap().1, None);
    let active: Vec<_> = events.iter().filter_map(|(time, value)| value.map(|value| (*time, value))).collect();
    assert!(!active.is_empty());
    for pair in active.windows(2) {
        assert!(pair[1].0.duration_since(pair[0].0) >= Duration::from_millis(250));
        if pair[0].1.phase == pair[1].1.phase {
            assert!(pair[1].1.done_bytes >= pair[0].1.done_bytes);
            assert!(pair[1].1.done_files >= pair[0].1.done_files);
        }
    }
    for value in active.into_iter().map(|(_, progress)| progress).chain([latest]) {
        assert_numeric_payload(value);
    }
}

fn assert_numeric_payload(value: SyncProgress) {
    let encoded = serde_json::to_value(value).unwrap();
    let object = encoded.as_object().unwrap();
    assert_eq!(object.len(), 8);
    assert!(object["phase"].is_string());
    assert!(object["percent"].is_null() || object["percent"].is_u64());
    for key in ["done_bytes", "total_bytes", "done_files", "total_files", "root_index", "root_total"] {
        assert!(object[key].is_u64());
    }
    let text = encoded.to_string();
    assert!(!text.contains("Sensitive") && !text.contains("Secret"));
}
