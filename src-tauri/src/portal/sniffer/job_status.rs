// 职责：限量记录同一文档的请求状态，保证重复请求不重复保存。
// 输入：已核验的标签／文档／请求 ID，以及任务的状态变化。
// 输出：幂等回执、主窗事件及多个等待者共享的终态。
use std::collections::HashMap;

use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::sync::watch;

use super::{job_filing::Outcome, jobs::busy, stale};
use crate::{
    models::{IpcError, PortalDirectRequest, PortalJobState, PortalJobStatus},
    portal::Portal,
};

const MAX_RECORDS: usize = 2048;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Key(String, String, String);

type ResultValue = Result<String, IpcError>;
type Terminal = Option<ResultValue>;
pub(super) type Waiter = watch::Receiver<Terminal>;
pub(super) type Observer = Box<dyn Fn(PortalJobStatus) + Send + Sync + 'static>;

struct Entry {
    status: PortalJobStatus,
    terminal: watch::Sender<Terminal>,
    orphaned: bool,
}

#[derive(Default)]
pub(super) struct Ledger(HashMap<Key, Entry>);

impl From<&PortalDirectRequest> for Key {
    fn from(r: &PortalDirectRequest) -> Self {
        Self(r.tab_id.clone(), r.epoch.clone(), r.request_id.clone())
    }
}

impl Ledger {
    #[cfg(windows)]
    pub(super) fn status(&self, tab: &str, epoch: &str, id: &str) -> Option<PortalJobStatus> {
        self.0
            .get(&Key(tab.into(), epoch.into(), id.into()))
            .map(|e| e.status.clone())
    }

    pub(super) fn replay(&self, key: &Key) -> Option<(PortalJobStatus, Waiter)> {
        self.0
            .get(key)
            .map(|e| (e.status.clone(), e.terminal.subscribe()))
    }

    pub(super) fn start(&mut self, key: Key) -> Result<(PortalJobStatus, Waiter), IpcError> {
        if self.0.len() >= MAX_RECORDS || self.0.contains_key(&key) {
            return Err(busy());
        }
        let status = PortalJobStatus {
            tab_id: key.0.clone(),
            epoch: key.1.clone(),
            request_id: key.2.clone(),
            state: PortalJobState::Accepted,
            asset_id: None,
            code: None,
            message: None,
        };
        let (terminal, receiver) = watch::channel(None);
        self.0.insert(
            key,
            Entry {
                status: status.clone(),
                terminal,
                orphaned: false,
            },
        );
        Ok((status, receiver))
    }

    fn update(&mut self, key: &Key, result: Option<Result<Outcome, IpcError>>) -> Option<PortalJobStatus> {
        let record = self.0.get_mut(key)?;
        if record.terminal.borrow().is_some() { return None; }
        match &result {
            None => record.status.state = PortalJobState::Downloading,
            Some(Ok(outcome)) => {
                let (state, asset) = match outcome {
                    Outcome::Saved(id) => (PortalJobState::Saved, id),
                    Outcome::Duplicate(id) => (PortalJobState::Duplicate, id),
                };
                record.status.state = state;
                record.status.asset_id = Some(asset.clone());
            }
            Some(Err(err)) => {
                record.status.state = PortalJobState::Failed;
                record.status.code = Some(err.code.clone());
                record.status.message = Some(err.message.clone());
            }
        }
        let visible = (!record.orphaned).then(|| record.status.clone());
        if let Some(result) = result {
            record.terminal.send_replace(Some(result.map(|outcome| match outcome {
                Outcome::Saved(id) | Outcome::Duplicate(id) => id,
            })));
            if record.orphaned {
                self.0.remove(key);
            }
        }
        visible
    }

    pub(super) fn forget(&mut self, tab: &str, epoch: &str) {
        self.0.retain(|key, entry| {
            if key.0 == tab && key.1 == epoch {
                entry.orphaned = true;
                entry.terminal.borrow().is_none()
            } else {
                true
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn download_failure_preserves_reason_without_asset() {
        let mut ledger = Ledger::default();
        let key = Key("tab".into(), "epoch".into(), "request".into());
        let (_, rx) = ledger.start(key.clone()).unwrap();
        let error = IpcError::new("sniffer_unavailable", "素材服务器返回 HTTP 503");
        let status = ledger.update(&key, Some(Err(error))).unwrap();
        assert_eq!(status.state, PortalJobState::Failed);
        assert_eq!(status.message.as_deref(), Some("素材服务器返回 HTTP 503"));
        assert!(status.asset_id.is_none());
        assert_eq!(wait(rx).await.unwrap_err().code, "sniffer_unavailable");
    }

    #[tokio::test]
    async fn repeated_request_shares_waiter_and_authoritative_terminal() {
        for duplicate in [false, true] {
            let mut ledger = Ledger::default();
            let key = Key("tab".into(), "epoch".into(), "request".into());
            let (first, rx) = ledger.start(key.clone()).unwrap();
            assert_eq!(first.state, PortalJobState::Accepted);
            assert!(ledger.start(key.clone()).is_err());
            let (_, other) = ledger.replay(&key).unwrap();
            assert_eq!(ledger.update(&key, None).unwrap().state, PortalJobState::Downloading);
            let outcome = if duplicate { Outcome::Duplicate("asset".into()) } else { Outcome::Saved("asset".into()) };
            let done = ledger.update(&key, Some(Ok(outcome))).unwrap();
            assert_eq!(done.state, if duplicate { PortalJobState::Duplicate } else { PortalJobState::Saved });
            assert_eq!(done.asset_id.as_deref(), Some("asset"));
            assert!(ledger.update(&key, None).is_none());
            assert_eq!(wait(rx).await.unwrap(), wait(other).await.unwrap());
            #[cfg(windows)] {
                assert_eq!(ledger.status("tab", "epoch", "request").unwrap().state, done.state);
                assert!(ledger.status("other", "epoch", "request").is_none());
            }
            ledger.forget("tab", "epoch");
            assert!(ledger.replay(&key).is_none());
        }
    }
}

pub(super) async fn wait(mut rx: Waiter) -> ResultValue {
    loop {
        if let Some(result) = rx.borrow_and_update().clone() {
            return result;
        }
        rx.changed().await.map_err(|_| stale())?;
    }
}

pub(super) fn emit(app: &AppHandle, status: PortalJobStatus, observer: Option<&Observer>) {
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "portal-direct-status",
        status.clone(),
    );
    if let Some(observer) = observer {
        observer(status);
    }
}

pub(super) fn update(
    app: &AppHandle,
    key: &Key,
    result: Option<Result<Outcome, IpcError>>,
    observer: Option<&Observer>,
) {
    let status = app
        .state::<Portal>()
        .sniffer
        .lock()
        .unwrap()
        .ledger
        .update(key, result);
    if let Some(status) = status {
        emit(app, status, observer);
    }
}
