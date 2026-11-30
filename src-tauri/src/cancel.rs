// 职责：跨模块共享的协作式取消令牌。
// 输入：调用方的取消请求（UI 取消、剪辑避让、内存压力）。
// 输出：可克隆、线程安全的 is_cancelled 查询；不负责终止子进程。
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
