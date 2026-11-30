// 职责：在守护发送的空闲信号内调度已配置的同步操作。
// 输入：同步协调器、空闲预算和取消令牌。
// 输出：一次受同一单飞租约约束的备份或双向同步。
use std::sync::Arc;

use crate::{cancel::CancelToken, hooks::{HookSubscriber, IdleBudget}, models::{SyncAction, SyncMode}};
use super::SyncEngine;

pub struct SyncIdleHook(pub Arc<SyncEngine>);

impl HookSubscriber for SyncIdleHook {
    fn on_idle_tick(&self, _budget: IdleBudget, cancel: &CancelToken) {
        let status = self.0.status();
        if !status.connected || !status.rclone_available || cancel.is_cancelled() {
            return;
        }
        let action = match status.mode {
            SyncMode::Disabled => return,
            SyncMode::Backup => SyncAction::Backup,
            SyncMode::IdleBisync => SyncAction::Bisync,
        };
        let _ = self.0.transfer(action, cancel);
    }
}
