// 职责：定义索引后与闲时两个扩展钩子的签名及最小分发器。
// 输入：索引提交成功的 asset_id；调度闸门开放时的 IdleBudget。
// 输出：向订阅者投递事件；订阅者拿不到写连接。不负责调度闸门判断与有界队列（后续步骤）。
use std::sync::Arc;

use crate::cancel::CancelToken;

/// 闲时预算：本轮可用时长与内存余量（无限档为 None）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleBudget {
    pub max_duration_ms: u64,
    pub memory_headroom_bytes: Option<u64>,
}

/// 扩展订阅者。实现必须可取消、对重复投递幂等，且不得持有写连接。
pub trait HookSubscriber: Send + Sync {
    /// 索引事务提交成功后投递。
    fn on_asset_indexed(&self, _asset_id: &str, _cancel: &CancelToken) {}
    /// 完整快扫已释放扫描锁，仅入队，不在调用线程导入历史数据。
    fn on_root_index_complete(&self, _root: &str) {}
    /// 首次历史整理信息导入持久化后投递，不包含素材数据。
    fn on_historical_metadata_imported(&self) {}
    /// 仅在调度闸门开放时投递。
    fn on_idle_tick(&self, _budget: IdleBudget, _cancel: &CancelToken) {}
}

/// 最小分发器：当前同步遍历订阅者；阶段 1 换成低优先级有界消费者。
#[derive(Default, Clone)]
pub struct HookBus {
    subscribers: Vec<Arc<dyn HookSubscriber>>,
}

impl HookBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&mut self, sub: Arc<dyn HookSubscriber>) {
        self.subscribers.push(sub);
    }

    pub fn on_asset_indexed(&self, asset_id: &str, cancel: &CancelToken) {
        for sub in &self.subscribers {
            if cancel.is_cancelled() {
                return;
            }
            sub.on_asset_indexed(asset_id, cancel);
        }
    }

    pub(crate) fn on_root_index_complete(&self, root: &str) {
        for sub in &self.subscribers {
            sub.on_root_index_complete(root);
        }
    }

    pub fn on_historical_metadata_imported(&self) {
        for sub in &self.subscribers {
            sub.on_historical_metadata_imported();
        }
    }

    pub fn on_idle_tick(&self, budget: IdleBudget, cancel: &CancelToken) {
        for sub in &self.subscribers {
            if cancel.is_cancelled() {
                return;
            }
            sub.on_idle_tick(budget, cancel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Counter(AtomicUsize);
    impl HookSubscriber for Counter {
        fn on_asset_indexed(&self, _id: &str, _c: &CancelToken) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn dispatch_and_cancel() {
        let counter = Arc::new(Counter::default());
        let mut bus = HookBus::new();
        bus.subscribe(counter.clone());
        let token = CancelToken::new();
        bus.on_asset_indexed("24444444-4444-4444-8444-444444444444", &token);
        bus.on_idle_tick(IdleBudget { max_duration_ms: 1000, memory_headroom_bytes: None }, &token);
        token.cancel();
        bus.on_asset_indexed("24444444-4444-4444-8444-444444444444", &token);
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    }
}
