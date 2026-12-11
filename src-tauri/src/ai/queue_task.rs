// 职责：持有一项 AI 队列工作的身份、取消信号和重试状态。
// 输入：素材、挂载和手动优先级。
// 输出：立即可调度的初始任务。
use std::time::Instant;

use crate::cancel::CancelToken;

#[derive(Clone)]
pub(in crate::ai) struct Task {
    pub asset: String,
    pub root: String,
    pub manual: bool,
    pub cancel: CancelToken,
    pub attempt: u8,
    pub not_before: Instant,
}

impl Task {
    pub fn new(asset: String, root: String, manual: bool) -> Self {
        Self {
            asset,
            root,
            manual,
            cancel: CancelToken::new(),
            attempt: 0,
            not_before: Instant::now(),
        }
    }
}
