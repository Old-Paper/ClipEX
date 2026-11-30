// 职责：压测高频预览代数与唯一 FFmpeg 作业槽。
// 输入：临时索引中的两个 ProRes 样本及真实并发回环连接。
// 输出：旧请求拒绝、进程槽独占和仅本测试子进程无残留的断言。
use super::{
    fixtures::{Library, PRORES, STRESS},
    transport::Playback,
    PLAYBACK_TESTS,
};
use clipex_lib::media::{
    stream_server::PreviewEngine,
    video_contract::{PlaybackRoute, PreviewMode},
};
use reqwest::{header, StatusCode};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::time::sleep;

#[tokio::test]
async fn rapid_epoch_switches_cancel_workers_and_keep_the_slot_exclusive() {
    let _serial = PLAYBACK_TESTS.lock().unwrap();
    let lib = Library::new(&[PRORES, STRESS]);
    let playback = Playback::new(&lib).await;
    let initial = drained(&playback.engine).await;
    assert!(test_tool_processes().is_empty());

    let mut epoch = 0;
    for _ in 0..5 {
        epoch += 1;
        let live = playback.begin(STRESS, PreviewMode::Hover, epoch).await;
        assert_eq!(live.route, PlaybackRoute::LiveStream);
        let mut active = playback
            .client
            .get(&live.url)
            .header(header::RANGE, "bytes=0-")
            .send()
            .await
            .unwrap();
        assert_eq!(active.status(), StatusCode::OK);
        assert!(
            active.chunk().await.unwrap().is_some(),
            "test must reach an active transcode"
        );
        let running = playback.engine.worker_counts();
        assert_eq!(running.0 - running.1, 1, "one process must hold the slot");
        let children = test_tool_processes();
        assert_eq!(children.len(), 1, "owned test FFmpeg process: {children:?}");
        let conflict = playback.client.get(&live.url).send().await.unwrap();
        assert_eq!(conflict.status(), StatusCode::CONFLICT);
        assert_eq!(
            playback.engine.worker_counts(),
            running,
            "duplicate GET may not spawn another worker"
        );
        if epoch > 1 {
            playback.engine.cancel(epoch - 1);
            assert!(
                playback.engine.is_current(epoch),
                "a late cancel must not affect a newer epoch"
            );
        }

        // Hold the old response open across a real handoff, and sample the shared slot
        // while the next connection queues and starts on a different asset.
        epoch += 1;
        let next = playback.begin(PRORES, PreviewMode::Hover, epoch).await;
        let mut handoff = std::pin::pin!(playback.client.get(next.url).send());
        let next_response = loop {
            assert_single_worker(&playback.engine);
            tokio::select! {
                result = &mut handoff => break result.unwrap(),
                () = sleep(Duration::from_millis(2)) => {}
            }
        };
        assert_eq!(next_response.status(), StatusCode::OK);
        let handed_off = playback.engine.worker_counts();
        assert!(
            handed_off.0 > running.0 && handed_off.1 > running.1,
            "the new epoch must spawn a replacement after the old one is reaped"
        );
        assert_single_worker(&playback.engine);

        // Race further requests against successive epochs. Transient requests may be
        // rejected before spawning; every spawned request must settle after cancellation.
        let mut raced = Vec::new();
        for j in 0..5 {
            epoch += 1;
            let name = if j % 2 == 0 { PRORES } else { STRESS };
            let newer = playback.begin(name, PreviewMode::Hover, epoch).await;
            let client = playback.client.clone();
            raced.push(tokio::spawn(
                async move { client.get(newer.url).send().await },
            ));
            tokio::task::yield_now().await;
            assert_single_worker(&playback.engine);
        }
        assert!(
            playback.engine.advance(epoch - 1).is_none(),
            "older epoch cannot take the slot back"
        );
        playback.engine.cancel(epoch);
        drop(next_response);
        drop(active);
        for request in raced {
            match request.await.unwrap() {
                Ok(response) => assert!(matches!(
                    response.status(),
                    StatusCode::OK | StatusCode::GONE | StatusCode::SERVICE_UNAVAILABLE
                )),
                Err(error) => assert!(!error.is_timeout(), "cancelled request timed out: {error}"),
            }
        }
        let old_request = playback.client.get(&live.url).send().await.unwrap();
        assert_eq!(old_request.status(), StatusCode::GONE);
        drained(&playback.engine).await;
    }
    playback.engine.clear();
    let final_counts = drained(&playback.engine).await;
    assert!(
        final_counts.0 >= initial.0 + 10,
        "test must exercise real repeated spawns"
    );
    assert!(
        test_tool_processes().is_empty(),
        "FFmpeg/FFprobe child survived cancellation"
    );
}

fn assert_single_worker(engine: &PreviewEngine) {
    let (started, reaped) = engine.worker_counts();
    assert!(
        reaped <= started && started - reaped <= 1,
        "spawned {started}, reaped {reaped}"
    );
}

async fn drained(engine: &PreviewEngine) -> (usize, usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let counts = engine.worker_counts();
        if counts.0 == counts.1 && test_tool_processes().is_empty() {
            return counts;
        }
        assert!(
            Instant::now() < deadline,
            "preview worker did not drain: {counts:?}"
        );
        sleep(Duration::from_millis(15)).await;
    }
}

fn test_tool_processes() -> Vec<(u32, u64)> {
    let owner = Pid::from_u32(std::process::id());
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let suffix = std::env::consts::EXE_SUFFIX;
    let names = [format!("ffmpeg{suffix}"), format!("ffprobe{suffix}")];
    sys.processes()
        .values()
        .filter(|process| {
            process.parent() == Some(owner)
                && names
                    .iter()
                    .any(|name| process.name().to_string_lossy().eq_ignore_ascii_case(name))
        })
        .map(|process| (process.pid().as_u32(), process.start_time()))
        .collect()
}
