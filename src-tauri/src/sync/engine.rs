// 职责：仲裁同步与账户操作单飞、维护脱敏状态、消费守护闲时信号。
// 输入：本机库、当前设置、守护租约、手动动作及空闲取消令牌。
// 输出：唯一在途操作及原子状态视图；不会在监控线程运行传输。
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};

use crate::{
    cancel::CancelToken,
    db::AppDb,
    guard::Guard,
    models::{
        AppSettings, IpcError, SyncAction, SyncPhase, SyncProgressPhase, SyncState, SyncStatus,
    },
};

use super::{merge, rclone::RcloneStorageProvider, vault::TokenVault};

#[path = "engine_idle.rs"]
mod idle;
#[path = "engine_progress.rs"]
pub(super) mod progress;
pub use idle::SyncIdleHook;

#[cfg(all(test, windows))]
#[path = "engine_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    Authorize,
    Transfer,
    Configure,
}

#[derive(Default)]
struct Inner {
    active: Option<(Slot, CancelToken)>,
    status: SyncStatus,
    delivery: progress::Delivery,
}

pub struct SyncEngine {
    pub(super) db: Arc<AppDb>,
    pub(super) settings: Arc<RwLock<AppSettings>>,
    guard: Arc<Guard>,
    pub(super) data_dir: PathBuf,
    pub(super) private: PathBuf,
    pub(super) sidecar: Option<PathBuf>,
    pub(super) device_id: String,
    pub(super) vault: Arc<TokenVault>,
    pub(super) account_lock: Arc<Mutex<()>>,
    pub(crate) order_slot: Arc<Mutex<()>>,
    inner: Arc<Mutex<Inner>>,
}

impl SyncEngine {
    pub fn new(
        db: Arc<AppDb>,
        settings: Arc<RwLock<AppSettings>>,
        guard: Arc<Guard>,
        data_dir: PathBuf,
        sidecar: Option<PathBuf>,
        device_id: String,
    ) -> Self {
        let private = data_dir.join("sync");
        let vault = Arc::new(TokenVault::new(&private));
        let engine = Self {
            db,
            settings,
            guard,
            data_dir,
            private,
            sidecar,
            device_id,
            vault,
            account_lock: Default::default(),
            order_slot: Default::default(),
            inner: Default::default(),
        };
        engine.reload_status();
        engine.count_conflicts();
        engine
    }

    pub fn status(&self) -> SyncStatus {
        let mode = self.settings.read().unwrap().sync.mode;
        let guard = self.guard.status();
        let mut status = self.inner.lock().unwrap().status.clone();
        status.mode = mode;
        status.rclone_available = RcloneStorageProvider::available(self.sidecar.as_deref());
        if matches!(status.state, SyncState::Idle | SyncState::PausedByGuard)
            || (status.state == SyncState::Syncing && guard.background_paused)
        {
            status.state = if guard.background_paused {
                SyncState::PausedByGuard
            } else if status.state == SyncState::Syncing {
                SyncState::Syncing
            } else {
                SyncState::Idle
            };
        }
        status
    }

    pub(super) fn set_account(&self, email: Option<String>) {
        let mut inner = self.inner.lock().unwrap();
        inner.status.connected = email.is_some();
        inner.status.account_email = email;
    }

    pub(super) fn reload_status(&self) {
        let client_id = self.settings.read().unwrap().sync.oauth_client_id.clone();
        let account = self
            .vault
            .load()
            .ok()
            .flatten()
            .and_then(|record| record.tokens)
            .filter(|token| Some(token.client_id.as_str()) == client_id.as_deref());
        self.set_account(account.map(|token| token.email.clone()));
    }

    pub fn conflicts(&self) -> Result<Vec<crate::models::SyncConflictInfo>, IpcError> {
        merge::list_sync_conflicts(&self.private.join("conflicts"))
            .map_err(|_| IpcError::new("conflict_read_failed", "无法读取本地冲突记录。"))
    }

    fn count_conflicts(&self) {
        if let Ok(items) = self.conflicts() {
            self.inner.lock().unwrap().status.conflict_count =
                u32::try_from(items.len()).unwrap_or(u32::MAX);
        }
    }

    pub(super) fn reserve(&self, slot: Slot, cancel: CancelToken) -> Result<Lease<'_>, IpcError> {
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
            Slot::Configure => SyncState::Idle,
        };
        inner.status.current_phase = match slot {
            Slot::Authorize => Some(SyncPhase::Authorize),
            Slot::Transfer => Some(SyncPhase::Preflight),
            Slot::Configure => None,
        };
        if slot == Slot::Transfer {
            let Inner {
                delivery, status, ..
            } = &mut *inner;
            delivery.begin(&mut status.progress, SyncProgressPhase::Preflight);
        }
        Ok(Lease {
            engine: self,
            outcome: None,
            slot,
        })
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
    }
    pub fn stop(&self) {
        self.cancel(None);
    }

    pub(super) fn phase(&self, phase: SyncPhase) {
        let mut inner = self.inner.lock().unwrap();
        inner.status.current_phase = Some(phase);
        let progress = match phase {
            SyncPhase::DownloadMetadata => SyncProgressPhase::DownloadSnapshot,
            SyncPhase::ExportMetadata => SyncProgressPhase::ExportSnapshot,
            SyncPhase::BackupMedia => SyncProgressPhase::SyncMedia,
            SyncPhase::RestoreMedia => SyncProgressPhase::RestoreMedia,
            SyncPhase::BisyncMedia => SyncProgressPhase::Bisync,
            SyncPhase::UploadMetadata => SyncProgressPhase::UploadSnapshot,
            _ => return,
        };
        if matches!(&inner.active, Some((Slot::Transfer, _))) {
            let Inner {
                delivery, status, ..
            } = &mut *inner;
            delivery.begin(&mut status.progress, progress);
        }
    }

    pub fn trigger(&self, action: SyncAction) -> Result<(), IpcError> {
        let work = self.guard.begin_work().map_err(|_| guard_paused())?;
        self.transfer(action, &work.cancel)
    }

    fn transfer(&self, action: SyncAction, cancel: &CancelToken) -> Result<(), IpcError> {
        let guard = self.guard.status();
        if guard.editor_active || guard.memory_shedding {
            return Err(guard_paused());
        }
        let lease = self.reserve(Slot::Transfer, cancel.clone())?;
        let result = self.run_action(action, cancel).map_err(|error| {
            // Generic I/O conversion can carry private paths. Keep them out of sync IPC/state.
            if error.code == "io_error" {
                IpcError::new(
                    "sync_local_io",
                    "无法读取或写入本地同步数据，请检查权限与磁盘空间。",
                )
            } else {
                error
            }
        });
        self.count_conflicts();
        lease.finish(result)
    }
}

pub(super) fn guard_paused() -> IpcError {
    IpcError::new(
        "guard_paused",
        "检测到剪辑软件正在运行或内存压力，已暂停同步。",
    )
}

pub(super) fn check_cancel(cancel: &CancelToken) -> Result<(), IpcError> {
    if cancel.is_cancelled() {
        Err(IpcError::new("sync_cancelled", "同步已取消。"))
    } else {
        Ok(())
    }
}

pub(super) struct Lease<'a> {
    engine: &'a SyncEngine,
    slot: Slot,
    outcome: Option<Result<(), IpcError>>,
}

impl Lease<'_> {
    pub(super) fn finish<T>(mut self, result: Result<T, IpcError>) -> Result<T, IpcError> {
        let result = if self.slot == Slot::Transfer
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
                inner.status.last_sync_at = Some(super::now_ms());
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
