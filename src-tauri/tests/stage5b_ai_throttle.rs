// 职责：验证批量请求的起始间隔、即时打断和真实 HTTP 429 提示。
// 输入：临时库中的合成图片、可切换的剪辑器状态及 127.0.0.1:0 Mock。
// 输出：按请求计时及无额外请求的离线断言。
#[allow(dead_code)]
#[path = "support/stage1.rs"]
mod stage1;
#[allow(dead_code)]
#[path = "support/stage5a_ai_mock.rs"]
mod mock;

use clipex_lib::{
    ai::AiService,
    models::{
        AiConfigUpdate, AiProviderKind, AiProviderPreset, AiQueueAction, AiQueuePhase, AiSearchMode,
        AiSearchRequest, AssetCardQuery,
    },
};
use mock::{Mock, Reply};
use stage1::Library;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

struct Setup {
    library: Library,
    service: Arc<AiService>,
    editor: Arc<AtomicBool>,
    guard_seen: Arc<AtomicU32>,
    ids: Vec<String>,
}

impl Setup {
    fn new(mock: &Mock, count: u8, interval_ms: u32) -> Self {
        let library = Library::new();
        let editor = Arc::new(AtomicBool::new(false));
        let guard_seen = Arc::new(AtomicU32::new(0));
        let active = editor.clone();
        let observed = guard_seen.clone();
        let mut service = AiService::new(
            library.state.db.clone(),
            library.state.data_dir.clone(),
            None,
            move || {
                let active = active.load(Ordering::Acquire);
                if active {
                    observed.fetch_add(1, Ordering::Release);
                }
                active
            },
        );
        service.restrict_to_local(library.state.data_dir.join("offline-ai-throttle"));
        let service = Arc::new(service);
        service.save_config(Self::config(mock, interval_ms)).unwrap();
        let names: Vec<_> = (0..count).map(|i| format!("synthetic-{i}.png")).collect();
        for (i, name) in names.iter().enumerate() {
            let color = image::Rgb([i as u8 * 43, 60u8, 120u8]);
            image::RgbImage::from_pixel(48, 48, color)
                .save(library.root.join(name))
                .unwrap();
        }
        assert_eq!(library.scan(false).indexed, u32::from(count));
        let mut ids: Vec<_> = names.iter().map(|name| library.card(name).asset_id).collect();
        ids.sort_unstable();
        Self { library, service, editor, guard_seen, ids }
    }

    fn config(mock: &Mock, interval_ms: u32) -> AiConfigUpdate {
        AiConfigUpdate {
            enabled: true,
            provider_kind: AiProviderKind::Local,
            preset: Some(AiProviderPreset::CustomOrLocal),
            base_url: format!("{}/v1", mock.url),
            model_id: "synthetic-throttle".into(),
            batch_interval_ms: Some(interval_ms),
            ..Default::default()
        }
    }

    fn start(&self) {
        self.service.start_batch(self.library.root_id.clone()).unwrap();
    }

    fn waiting_with(&self, count: u32) -> bool {
        let view = self.service.queue_view();
        view.active_asset_id.is_none() && view.pending == count
    }
}

fn wait_for(limit: Duration, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < limit, "condition not met after {limit:?}");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn three_batch_http_starts_respect_minimum_spacing() {
    let mock = Mock::new(vec![Reply::Suggest, Reply::Suggest, Reply::Suggest]);
    // Use 200 ms for dispatch to allow at most 20 ms of loopback observation jitter.
    let f = Setup::new(&mock, 3, 200);
    f.start();
    let [first, second, third] = std::array::from_fn(|_| mock.request());
    for spacing in [second.at - first.at, third.at - second.at] {
        assert!(spacing >= Duration::from_millis(180), "batch spacing was {spacing:?}");
    }
    wait_for(Duration::from_secs(4), || f.service.queue_view().phase == AiQueuePhase::Idle);
    assert_eq!(f.service.queue_view().completed, 3);
}

#[test]
fn manual_probe_and_semantic_bypass_wait_and_stop_clears_pending_within_100ms() {
    let mock = Mock::new(vec![
        Reply::Suggest,
        Reply::Probe,
        Reply::Expand(serde_json::json!({"categories": [], "moods": [], "keywords": ["灯塔"]})),
        Reply::Suggest,
    ]);
    let f = Setup::new(&mock, 3, 4_200);
    f.start();
    let first = mock.request();
    wait_for(Duration::from_secs(2), || f.waiting_with(2));
    tauri::async_runtime::block_on(f.service.probe()).unwrap();
    let probe = mock.request();
    let semantic = tauri::async_runtime::block_on(f.service.search_assets(AiSearchRequest {
        query: AssetCardQuery {
            root_id: Some(f.library.root_id.clone()),
            search_text: Some("灯塔".into()),
            limit: 20,
            ..Default::default()
        },
        mode: AiSearchMode::Semantic,
        ..Default::default()
    })).unwrap();
    assert!(!semantic.degraded);
    assert_eq!(semantic.expansion.keywords, ["灯塔"]);
    let expansion = mock.request();
    f.service.recognize(f.ids[2].clone(), Some(f.library.root_id.clone())).unwrap();
    let manual = mock.request();
    assert!(probe.at - first.at < Duration::from_millis(4_200));
    assert!(expansion.at - first.at < Duration::from_millis(4_200));
    assert!(manual.at - first.at < Duration::from_millis(4_200));
    wait_for(Duration::from_secs(2), || f.waiting_with(1));
    let stop = Instant::now();
    f.service.control(AiQueueAction::Cancel).unwrap();
    wait_for(Duration::from_millis(100), || f.service.queue_view().phase == AiQueuePhase::Idle);
    assert!(stop.elapsed() < Duration::from_millis(100));
    assert_eq!(f.service.queue_view().pending, 0);
    mock.expect_quiet(Duration::from_millis(150));
}

#[test]
fn guard_interrupts_wait_and_configuration_switch_discards_old_batch() {
    let mock = Mock::new(vec![Reply::Suggest]);
    let f = Setup::new(&mock, 2, 400);
    f.start();
    mock.request();
    wait_for(Duration::from_secs(2), || f.waiting_with(1));
    f.editor.store(true, Ordering::Release);
    // Do not call queue_view here: the worker itself must observe Guard before the deadline.
    wait_for(Duration::from_millis(100), || f.guard_seen.load(Ordering::Acquire) > 0);
    assert!(f.service.queue_view().phase == AiQueuePhase::EditorPause);
    mock.expect_quiet(Duration::from_millis(450));
    let service = Arc::clone(&f.service);
    let update = Setup::config(&mock, 0);
    let (started, timing) = std::sync::mpsc::channel();
    let save = thread::spawn(move || {
        started.send(Instant::now()).unwrap();
        service.save_config(update).unwrap();
    });
    // The latency bound covers discarding the old queue, not flushing settings to disk.
    let stop = timing.recv().unwrap();
    wait_for(Duration::from_millis(100), || f.service.queue_view().phase == AiQueuePhase::Idle);
    assert!(stop.elapsed() < Duration::from_millis(100));
    save.join().unwrap();
    f.editor.store(false, Ordering::Release);
    assert_eq!(f.service.queue_view().pending, 0);
    mock.expect_quiet(Duration::from_millis(150));
}

#[test]
fn throttled_connection_probe_reports_http_429_without_retrying() {
    let mock = Mock::new(vec![Reply::RateLimited(0)]);
    let f = Setup::new(&mock, 0, 4_200);
    let error = tauri::async_runtime::block_on(f.service.probe()).err().unwrap();
    assert_eq!(error.code, "ai_rate_limited");
    for expected in ["429", "频率", "每日配额", "4.2 秒"] {
        assert!(error.message.contains(expected), "{}", error.message);
    }
    mock.request();
    mock.expect_quiet(Duration::from_millis(100));
}
