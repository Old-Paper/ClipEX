// 职责：验证已有 AI 队列的节流、避让与暂停。
// 输入：无网络的合成队列任务。
// 输出：队列调度与退避断言。
use super::*;

#[test]
fn throttle_is_measured_from_last_dispatch_and_combines_with_retry_backoff() {
    let mut queue = Queue::default();
    queue.start("root".into(), vec!["batch".into()]).unwrap();
    let interval = Duration::from_millis(180);
    assert!(queue.ready(false, interval));
    // Pin the clock anchor to the future so this assertion does not depend on scheduling.
    let anchor = Instant::now() + Duration::from_secs(10);
    queue.last_batch_dispatch = Some(anchor);
    let delay = queue.batch_delay(interval).unwrap();
    assert!(Instant::now() + delay >= anchor + interval);
    assert!(queue.next(false, interval).is_none());
    queue.batch.front_mut().unwrap().not_before = anchor + Duration::from_secs(3);
    let delay = queue.batch_delay(interval).unwrap();
    assert!(Instant::now() + delay >= anchor + Duration::from_secs(3));
    queue.enqueue(Task::new("manual".into(), "root".into(), true));
    assert!(queue.next(false, interval).unwrap().manual);
}

#[test]
fn deferred_batch_releases_slot_and_retains_pause_and_attempt() {
    let mut queue = Queue::default();
    queue
        .start("root".into(), vec!["a".into(), "b".into()])
        .unwrap();
    let mut first = queue.next(false, Duration::ZERO).unwrap();
    first.attempt = 1;
    first.not_before = Instant::now() + Duration::from_secs(15);
    queue.defer(first);
    assert!(queue.next(false, Duration::ZERO).is_none());
    assert_eq!(queue.view(false).pending, 2);
    queue.enqueue(Task::new("manual".into(), "root".into(), true));
    let manual = queue.next(true, Duration::ZERO).unwrap();
    assert!(manual.manual);
    queue.finish(&manual, None);
    assert!(queue.next(true, Duration::ZERO).is_none());
    queue.batch.front_mut().unwrap().not_before = Instant::now();
    queue.control(AiQueueAction::Pause);
    assert!(queue.next(false, Duration::ZERO).is_none());
    queue.control(AiQueueAction::Resume);
    let first = queue.next(false, Duration::ZERO).unwrap();
    assert_eq!(first.attempt, 1);
    queue.finish(&first, Some("ai_rate_limited"));
    assert!(queue.view(false).phase == AiQueuePhase::RateLimited);
    assert!(queue.next(false, Duration::ZERO).is_none());
    queue.control(AiQueueAction::Cancel);
    assert!(queue.view(false).phase == AiQueuePhase::Idle);
}
