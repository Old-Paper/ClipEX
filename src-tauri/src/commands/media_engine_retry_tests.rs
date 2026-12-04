// 职责：验证显式媒体引擎操作只将有限的失败音视频放回补齐队列。
// 输入：临时挂载库、工具状态和不同类型/状态/位置的索引记录。
// 输出：覆盖就绪门槛、重试公平性及非目标记录和文件不受影响的断言。
use super::after_engine_action;
use crate::{models::*, state::AppState};
use rusqlite::params;
use std::fs;

fn snapshot(ready: bool) -> MediaEngineHealth {
    let tool = MediaToolHealth {
        source: MediaEngineSource::Bundled,
        path: None,
        version: None,
        license: None,
        available: ready,
        fd_protocol: ready,
        failure: None,
        message: String::new(),
    };
    MediaEngineHealth {
        ready,
        ffprobe: tool.clone(),
        ffmpeg: tool,
        message: String::new(),
    }
}

#[test]
fn engine_action_retries_only_a_bounded_batch_of_located_failed_av() {
    let temp = tempfile::Builder::new()
        .prefix("clipex-engine-retry-")
        .tempdir()
        .unwrap();
    let data = temp.path().join("data");
    let root = temp.path().join("library");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&data).unwrap();
    let original = root.join("000.wav");
    let outside = temp.path().join("outside");
    fs::write(&original, b"source bytes").unwrap();
    fs::write(&outside, b"outside bytes").unwrap();
    let state = AppState::open(data.clone(), None).unwrap();
    let root_id = state.db.add_root(&root, &data).unwrap().root_id;
    state.db.writer().execute(move |c| {
        let tx = c.transaction()?;
        for n in 0..73 {
            let id = format!("{n:03}");
            let kind = match n { 65 => "image", 66 => "other", n if n % 2 == 0 => "audio", _ => "video" };
            let ext = match kind { "audio" => "wav", "video" => "mp4", "image" => "png", _ => "dat" };
            let status = match n { 67 => "ready", 68 => "unsupported", 69 => "pending", _ => "failed" };
            let name = format!("{id}.{ext}");
            tx.execute("INSERT INTO assets(asset_id,size_bytes,fingerprint,updated_at,device_id)
                        VALUES(?1,12,'test-digest',1,'test')", [&id])?;
            if n != 71 {
                tx.execute("INSERT INTO locations(asset_id,root_id,rel_path,file_name,file_mtime,path_key,missing)
                        VALUES(?1,?2,?3,?3,1,?3,?4)", params![id, root_id, name, n == 70])?;
            }
            tx.execute("INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at)
                        VALUES(?1,?2,?3,?4,1)", params![id,kind,ext,status])?;
        }
        tx.commit()
    }).unwrap();

    let indexed = || state.db.pending_enrichment("", 100).unwrap();
    assert_eq!(indexed(), ["069"]);
    after_engine_action(&state, snapshot(false));
    assert_eq!(indexed(), ["069"]);
    assert_eq!(state.enrichment.status().queued, 0);

    after_engine_action(&state, snapshot(true));
    let mut expected: Vec<_> = (0..64).map(|n| format!("{n:03}")).collect();
    expected.push("069".into());
    assert_eq!(indexed(), expected);
    assert_eq!(state.enrichment.status().queued, 64);
    assert!(
        state
            .db
            .work_for_enrichment("000")
            .unwrap()
            .unwrap()
            .indexed_at
            > 1
    );

    // Even if every processed clip was corrupt, the older untouched clips go first next time.
    state
        .db
        .writer()
        .execute(|c| {
            c.execute(
                "UPDATE media_meta SET thumb_status='failed' WHERE asset_id<'064'",
                [],
            )
        })
        .unwrap();
    assert_eq!(indexed(), ["069"]); // periodic pending recovery never rediscovers failures
    let batch = state.db.retry_failed_av().unwrap();
    assert_eq!(batch.len(), 64);
    for id in ["064", "072"] {
        assert!(batch.iter().any(|entry| entry == id));
    }
    let untouched = state
        .db
        .read(|c| {
            Ok(c.query_row(
        "SELECT count(*) FROM media_meta WHERE asset_id BETWEEN '065' AND '071' AND indexed_at=1",
        [], |r| r.get::<_, u32>(0),
    )?)
        })
        .unwrap();
    assert_eq!(untouched, 7);
    assert_eq!(fs::read(original).unwrap(), b"source bytes");
    assert_eq!(fs::read(outside).unwrap(), b"outside bytes");
    drop(state);
    temp.close().unwrap();
}
