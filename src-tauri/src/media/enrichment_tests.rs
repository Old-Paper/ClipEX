// 职责：以无宿主 UI 的测试覆盖待补齐任务调度与暂停。
// 输入：确定性 UUID、视口提示及模拟的退避时间。
// 输出：优先级、取消、去重与容量断言。
use super::*;

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn pick(queue: &EnrichmentQueue) -> (String, CancelToken) {
    match queue.next() {
        Next::Work(id, _, cancel) => (id, cancel),
        _ => panic!("expected an eligible task"),
    }
}

impl EnrichmentQueue {
    pub(crate) fn run_one_for_test(
        &self,
        state: &AppState,
    ) -> Option<live_events::MediaMetadataUpdate> {
        let (id, cancel) = pick(self);
        let outcome = enrichment_work::run(state, &id, &cancel);
        self.0.pending.lock().unwrap().running.remove(&id);
        match outcome {
            Outcome::Published(update) => Some(update),
            Outcome::Absent => None,
            _ => panic!("expected publication or an already-finished row for {id}"),
        }
    }
}

#[test]
fn hover_and_viewport_lead_ready_jobs_without_breaking_backoff() {
    let queue = EnrichmentQueue::default();
    let regular = id();
    let visible = id();
    let hover = id();
    let locked = id();
    for id in [&regular, &visible, &hover, &locked] {
        queue.enqueue(id.clone());
    }
    queue
        .0
        .pending
        .lock()
        .unwrap()
        .waiting
        .get_mut(&locked)
        .unwrap()
        .due += Duration::from_secs(60);
    queue.prioritize(vec![visible.clone(), locked.clone()], Some(hover.clone()));
    assert_eq!(pick(&queue).0, hover);
    assert_eq!(pick(&queue).0, visible);
    assert_eq!(pick(&queue).0, regular);
    assert!(matches!(queue.next(), Next::Wait(Some(_))));
}

#[test]
fn pause_cancels_active_jobs_without_dropping_background_work() {
    let queue = EnrichmentQueue::default();
    queue.enqueue(id());
    let (_, active) = pick(&queue);
    let pending = id();
    queue.enqueue(pending.clone());
    assert!(queue.toggle_paused());
    assert!(active.is_cancelled());
    assert_eq!(queue.status().queued, 1);
    assert!(matches!(queue.next(), Next::Wait(None)));
    queue.set_tray_paused(true);
    assert!(!queue.toggle_paused());
    assert!(queue.status().paused);
    assert!(matches!(queue.next(), Next::Wait(None)));
    assert!(queue.toggle_paused());
    queue.set_tray_paused(false);
    assert!(queue.status().paused);
    assert!(!queue.toggle_paused());
    assert_eq!(pick(&queue).0, pending);
}

#[test]
fn queue_overflow_requests_durable_refill_without_unbounded_hints() {
    let queue = EnrichmentQueue::default();
    for _ in 0..=MAX_QUEUE {
        queue.enqueue(id());
    }
    assert_eq!(queue.status().queued, MAX_QUEUE as u32);
    assert!(queue.0.pending.lock().unwrap().cursor.is_some());
    queue.prioritize((0..1000).map(|_| id()).collect(), Some(id()));
    let p = queue.0.pending.lock().unwrap();
    assert_eq!(p.visible.len(), VISIBLE_LIMIT);
    assert!(p.waiting.len() <= MAX_QUEUE + VISIBLE_LIMIT + 1);
}
