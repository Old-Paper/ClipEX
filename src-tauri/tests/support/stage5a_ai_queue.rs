// 职责：验证真实回环响应触发的排队、限流、编辑器避让及取消。
// 输入：分开的合成图片和可控停顿的 Mock 响应。
// 输出：串行顺序、429 退避上限、恢复及无落盘副作用的断言。
use super::{config, media, wait_idle, wait_until, Fixture, Mock, Reply, QUIET};
use clipex_lib::models::{AiQueueAction, AiQueuePhase, AiStatus};
use std::{
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};

fn photos(f: &Fixture, count: u8) -> Vec<String> {
    let files: Vec<_> = (0..count).map(|i| format!("fixture-{i}.png")).collect();
    for (i, name) in files.iter().enumerate() {
        f.write_image(name, (i as u8) * 17);
    }
    assert_eq!(f.library.scan(false).indexed, u32::from(count));
    let mut ids: Vec<_> = files.iter().map(|name| f.id(name)).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn batch_recovers_after_one_429_and_persists_suggestion() {
    let mock = Mock::new(vec![Reply::RateLimited(0), Reply::Suggest]);
    let f = Fixture::new();
    let ids = photos(&f, 1);
    let root = &f.library.root_id;
    f.service.save_config(config(&mock.url, None)).unwrap();
    f.service.start_batch(root.clone()).unwrap();

    let first = mock.request();
    let retry = mock.request();
    assert_eq!(media(&first), media(&retry));
    assert!(retry.at.duration_since(first.at) >= Duration::from_secs(2));
    wait_idle(&f.service);
    let record = f.service.get_asset(&ids[0], Some(root)).unwrap().unwrap();
    assert!(matches!(record.status, AiStatus::Ready));
    assert!(record.error_code.is_none());
    assert_eq!(f.service.queue_view().completed, 1);
    mock.expect_quiet(QUIET);
    f.assert_no_scratch();
}

#[test]
fn batch_429_retries_twice_respects_retry_after_and_pauses_remaining_work() {
    let mock = Mock::new(vec![
        Reply::RateLimited(3),
        Reply::RateLimited(0),
        Reply::RateLimited(0),
        Reply::Suggest,
    ]);
    let f = Fixture::new();
    let ids = photos(&f, 2);
    let root = &f.library.root_id;
    f.service.save_config(config(&mock.url, None)).unwrap();
    f.service.start_batch(root.clone()).unwrap();
    let first = mock.request();
    assert_eq!(media(&first).len(), 1);
    let second = mock.request();
    assert_eq!(media(&second), media(&first));
    assert!(second.at.duration_since(first.at) >= Duration::from_secs(3));
    let third = mock.request();
    assert_eq!(media(&third), media(&first));
    assert!(third.at.duration_since(second.at) >= Duration::from_secs(6));
    wait_until(|| f.service.queue_view().phase == AiQueuePhase::RateLimited);
    let view = f.service.queue_view();
    assert_eq!(view.last_error_code.as_deref(), Some("ai_rate_limited"));
    assert_eq!((view.completed, view.pending, view.total), (1, 1, 2));
    let failed = f.service.get_asset(&ids[0], Some(root)).unwrap().unwrap();
    assert!(matches!(failed.status, AiStatus::Failed));
    assert_eq!(failed.error_code.as_deref(), Some("ai_rate_limited"));
    assert!(f.service.get_asset(&ids[1], Some(root)).unwrap().is_none());
    mock.expect_quiet(QUIET);
    f.assert_no_scratch();

    f.service.control(AiQueueAction::Resume).unwrap();
    assert_ne!(media(&mock.request()), media(&first));
    wait_idle(&f.service);
    assert!(matches!(
        f.service
            .get_asset(&ids[1], Some(root))
            .unwrap()
            .unwrap()
            .status,
        AiStatus::Ready
    ));
    assert_eq!(f.service.queue_view().completed, 2);
    mock.expect_quiet(QUIET);
    f.assert_no_scratch();
}

#[test]
fn editor_blocks_next_batch_request_manual_takes_priority_and_active_cancel_does_not_persist() {
    let (done1, held1) = mpsc::channel();
    let (done3, held3) = mpsc::channel();
    let mock = Mock::new(vec![Reply::Hold(held1), Reply::Suggest, Reply::Hold(held3)]);
    let f = Fixture::new();
    let ids = photos(&f, 3);
    let root = &f.library.root_id;
    f.service.save_config(config(&mock.url, None)).unwrap();

    f.editor.store(true, Ordering::Release);
    f.service.start_batch(root.clone()).unwrap();
    assert!(f.service.queue_view().phase == AiQueuePhase::EditorPause);
    assert_eq!(f.service.queue_view().pending, 3);
    mock.expect_quiet(QUIET);
    f.editor.store(false, Ordering::Release);
    assert_eq!(media(&mock.request()).len(), 1);
    assert_eq!(
        f.service.queue_view().active_asset_id.as_ref(),
        Some(&ids[0])
    );
    let busy = tauri::async_runtime::block_on(f.service.probe())
        .err()
        .unwrap();
    assert_eq!(busy.code, "ai_busy");

    // Editor opens while a request is in flight. It may finish, but the next never starts.
    f.editor.store(true, Ordering::Release);
    done1.send(()).unwrap();
    wait_until(|| f.service.queue_view().phase == AiQueuePhase::EditorPause);
    assert_eq!(f.service.queue_view().completed, 1);
    assert!(f.service.get_asset(&ids[0], Some(root)).unwrap().is_some());
    mock.expect_quiet(QUIET);

    f.service
        .recognize(ids[2].clone(), Some(root.clone()))
        .unwrap();
    assert_eq!(media(&mock.request()).len(), 1);
    wait_until(|| f.service.queue_view().phase == AiQueuePhase::EditorPause);
    assert!(f.service.get_asset(&ids[2], Some(root)).unwrap().is_some());
    assert_eq!(f.service.queue_view().pending, 1);
    assert!(f.service.get_asset(&ids[1], Some(root)).unwrap().is_none());
    mock.expect_quiet(QUIET);

    f.service.control(AiQueueAction::Pause).unwrap();
    f.editor.store(false, Ordering::Release);
    assert!(f.service.queue_view().phase == AiQueuePhase::Paused);
    mock.expect_quiet(QUIET);
    f.service.control(AiQueueAction::Resume).unwrap();
    assert_eq!(media(&mock.request()).len(), 1);
    assert_eq!(
        f.service.queue_view().active_asset_id.as_ref(),
        Some(&ids[1])
    );
    f.service.control(AiQueueAction::Cancel).unwrap();
    done3.send(()).unwrap();
    wait_idle(&f.service);
    assert!(f.service.get_asset(&ids[1], Some(root)).unwrap().is_none());
    assert!(f.service.get_asset(&ids[0], Some(root)).unwrap().is_some());
    assert!(f.service.get_asset(&ids[2], Some(root)).unwrap().is_some());
    mock.expect_quiet(QUIET);
    f.assert_no_scratch();
}
