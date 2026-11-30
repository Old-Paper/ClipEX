// 职责：在队列许可和实时库位置校验下派发模型请求，处理有限退避。
// 输入：已验证媒体载荷、端点、当前任务和可选密钥。
// 输出：结构化模型建议、暂缓信号或固定错误。
use std::time::{Duration, Instant};

use crate::{db::ai::AiLocation, models::AiSuggestion};

use super::super::{
    config::Endpoint, payload, provider, queue::Task, transport::Failure, AiService,
};
use super::{canceled, cancelled, defer};

fn dispatch(service: &AiService, task: &Task) -> Result<(), Failure> {
    let mut queue = service.queue.lock().unwrap();
    if task.cancel.is_cancelled() {
        return Err(canceled());
    }
    if !task.manual {
        if !queue.batch_allowed((service.editor_active)()) {
            return Err(defer());
        }
        queue.mark_batch_dispatch();
    }
    Ok(())
}

pub(super) async fn suggest(
    service: &AiService,
    task: &mut Task,
    location: &AiLocation,
    endpoint: &Endpoint,
    key: Option<&str>,
    payload: payload::Payload,
) -> Result<AiSuggestion, Failure> {
    for attempt in task.attempt..=2 {
        if !task.manual && !service.batch_allowed() {
            return Err(defer());
        }
        if task.cancel.is_cancelled() {
            return Err(canceled());
        }
        let current = service
            .db
            .ai_location(&task.asset, Some(&task.root))
            .ok()
            .is_some_and(|row| {
                row.relative == location.relative && row.root.path_key == location.root.path_key
            });
        if !current {
            return Err(Failure::new("ai_offline", "素材已移出当前库。"));
        }
        let result = tokio::select! {
            biased;
            _ = cancelled(&task.cancel) => return Err(canceled()),
            // Resolve the current policy at dispatch, including after rate-limit backoff.
            result = provider::suggest(
                endpoint,
                service.network_proxy_config.as_ref(),
                key,
                payload.clone(),
                || dispatch(service, task),
            ) => result,
        };
        match result {
            Err(err) if err.code == "ai_rate_limited" && attempt < 2 => {
                let min = Duration::from_secs(if attempt == 0 { 2 } else { 6 });
                let delay = min
                    .max(err.retry_after.unwrap_or_default())
                    .min(Duration::from_secs(15));
                if !task.manual {
                    task.attempt = attempt + 1;
                    task.not_before = Instant::now() + delay;
                    return Err(defer());
                }
                tokio::select! {
                    biased;
                    _ = cancelled(&task.cancel) => return Err(canceled()),
                    _ = tokio::time::sleep(delay) => {},
                }
            }
            result => return result,
        }
    }
    unreachable!()
}
