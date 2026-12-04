// 职责：管理同步操作的独占租约、取消及最终状态。
// 输入：同步引擎、操作槽与可取消工作。
// 输出：单飞操作生命周期及脱敏完成状态。
use super::{
    guard_paused, CancelToken, Inner, IpcError, SyncEngine, SyncPhase, SyncProgressPhase, SyncState,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::sync) enum Slot {
    Authorize,
    Transfer,
    Configure,
    Conflict,
}

pub(in crate::sync) struct Lease<'a> {
    engine: &'a SyncEngine,
    slot: Slot,
    outcome: Option<Result<(), IpcError>>,
}

impl<'a> Lease<'a> {
    pub(super) fn new(engine: &'a SyncEngine, slot: Slot) -> Self {
        Self {
            engine,
            slot,
            outcome: None,
        }
    }

    pub(in crate::sync) fn finish<T>(mut self, result: Result<T, IpcError>) -> Result<T, IpcError> {
        let result = if matches!(self.slot, Slot::Transfer | Slot::Conflict)
            && self.engine.guard.status().background_paused
            && result
                .as_ref()
                .is_err_and(|err| err.code == "sync_cancelled")
        {
            Err(guard_paused())
        } else {
            result
        };
        self.outcome = Some(result.as_ref().map(|_| ()).map_err(Clone::clone));
        result
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut inner = self.engine.inner.lock().unwrap();
        inner.active = None;
        let phase = inner.status.current_phase.take();
        inner.status.state = SyncState::Idle;
        match self.outcome.take() {
            Some(Ok(())) if self.slot == Slot::Transfer => {
                inner.status.last_sync_at = Some(crate::sync::now_ms());
            }
            Some(Err(error)) if error.code == "guard_paused" => {
                inner.status.state = SyncState::PausedByGuard;
            }
            Some(Err(error))
                if !matches!(error.code.as_str(), "sync_cancelled" | "oauth_cancelled") =>
            {
                inner.status.last_error = Some(error);
                inner.status.last_error_phase = phase;
                inner.status.state = SyncState::Error;
            }
            _ => {}
        }
        if self.slot == Slot::Transfer {
            let Inner {
                delivery, status, ..
            } = &mut *inner;
            delivery.clear(&mut status.progress);
        }
    }
}

impl SyncEngine {
    pub(in crate::sync) fn reserve(
        &self,
        slot: Slot,
        cancel: CancelToken,
    ) -> Result<Lease<'_>, IpcError> {
        let mut inner = self.inner.lock().unwrap();
        if inner.active.is_some() {
            return Err(IpcError::new("sync_busy", "已有同步或账户操作正在进行。"));
        }
        inner.active = Some((slot, cancel));
        inner.status.last_error = None;
        inner.status.last_error_phase = None;
        inner.status.state = match slot {
            Slot::Authorize => SyncState::Authorizing,
            Slot::Transfer => SyncState::Syncing,
            Slot::Configure | Slot::Conflict => SyncState::Idle,
        };
        inner.status.current_phase = match slot {
            Slot::Authorize => Some(SyncPhase::Authorize),
            Slot::Transfer => Some(SyncPhase::Preflight),
            Slot::Configure | Slot::Conflict => None,
        };
        if slot == Slot::Transfer {
            let Inner {
                delivery, status, ..
            } = &mut *inner;
            delivery.begin(&mut status.progress, SyncProgressPhase::Preflight);
        }
        Ok(Lease::new(self, slot))
    }

    fn cancel(&self, slot: Option<Slot>) {
        if let Some((kind, cancel)) = &self.inner.lock().unwrap().active {
            if slot.is_none_or(|slot| slot == *kind) {
                cancel.cancel();
            }
        }
    }

    pub fn cancel_oauth(&self) {
        self.cancel(Some(Slot::Authorize));
    }
    pub fn cancel_sync(&self) {
        self.cancel(Some(Slot::Transfer));
        self.cancel(Some(Slot::Conflict));
    }
    pub fn stop(&self) {
        self.cancel(None);
    }
}
