// 职责：按标签管理嗅探文档、保存目标和限额。
// 输入：已验证的控制器消息、导航失效和可信主窗的目录选择。
// 输出：定向快照、独立目标修订和供任务使用的文档选择。
mod bucket;
#[cfg(windows)]
mod input_grant;
mod job_filing;
mod job_status;
mod jobs;
mod message;
#[cfg(windows)]
pub(super) mod native;
#[cfg(windows)]
mod probe_script;
#[cfg(windows)]
pub(super) mod receipt;
mod quick_policy;
#[cfg(test)]
mod quick_policy_tests;
mod transport;

use std::collections::HashMap;

use tauri::{AppHandle, Emitter, EventTarget, Manager};
use url::Url;

use self::bucket::Bucket;
use super::Portal;
use crate::{models::{IpcError, PortalDestination, PortalTargetAck, SnifferChange, SnifferPage}, state::AppState};

pub(crate) use jobs::{direct, download, preview};

#[derive(Default)]
pub(super) struct Sniffer {
    buckets: HashMap<String, Bucket>,
    targets: HashMap<String, Target>,
    #[cfg(windows)]
    challenges: HashMap<String, (u64, String, Url)>,
    next_target_rev: u32,
    limits: jobs::Limits,
    ledger: job_status::Ledger,
}

struct Target {
    seq: u32,
    rev: u32,
    destination: Option<PortalDestination>,
}

impl Sniffer {
    fn bucket(&self, tab: &str, epoch: &str) -> Result<&Bucket, IpcError> {
        self.buckets.get(tab).filter(|bucket| bucket.epoch == epoch).ok_or_else(stale)
    }

    fn target(&self, tab: &str, rev: u32) -> Result<&PortalDestination, IpcError> {
        self.targets.get(tab).filter(|target| target.rev == rev)
            .and_then(|target| target.destination.as_ref()).ok_or_else(no_target)
    }

    #[cfg(windows)]
    fn target_revision(&self, tab: &str) -> Result<u32, IpcError> {
        self.targets.get(tab).filter(|target| target.destination.is_some())
            .map(|target| target.rev).ok_or_else(no_target)
    }
}

fn source_url(page: &Url) -> String {
    let mut source = page.clone();
    source.set_fragment(None);
    source.set_query(None);
    source.into()
}

fn emit(app: &AppHandle, change: SnifferChange) {
    let _ = app.emit_to(EventTarget::webview_window("main"), "portal-sniffer-changed", change);
}

pub(crate) fn view(app: &AppHandle, tab: &str) -> Option<SnifferPage> {
    app.state::<Portal>().sniffer.lock().unwrap().buckets.get(tab).map(|bucket| bucket.view(tab))
}

pub(crate) fn clear(app: &AppHandle, tab: &str, epoch: &str) -> Result<(), IpcError> {
    let portal = app.state::<Portal>();
    let (change, generation) = {
        let mut state = portal.sniffer.lock().unwrap();
        state.bucket(tab, epoch)?;
        state.ledger.forget(tab, epoch);
        let bucket = state.buckets.get_mut(tab).ok_or_else(stale)?;
        bucket.clear();
        (bucket.change(tab, true), bucket.generation)
    };
    emit(app, change);
    #[cfg(windows)]
    native::rehandshake(app, tab, generation, epoch);
    #[cfg(not(windows))]
    let _ = generation;
    Ok(())
}

#[cfg(windows)]
pub(crate) async fn quick_target(
    app: AppHandle,
    workspace: String,
    tab: String,
    target: Option<PortalDestination>,
    seq: u32,
) -> Result<PortalTargetAck, IpcError> {
    let (ws, id) = (workspace.clone(), tab.clone());
    let rev = super::on_ui(&app, move |app| {
        super::lifecycle::validate_tab(app, &ws, &id)?;
        let portal = app.state::<Portal>();
        let mut state = portal.sniffer.lock().unwrap();
        if state.targets.get(&id).is_some_and(|last| seq <= last.seq) {
            return Err(stale());
        }
        let rev = state.next_target_rev.checked_add(1).ok_or_else(stale)?;
        state.next_target_rev = rev;
        state.targets.insert(id, Target { seq, rev, destination: None });
        Ok(rev)
    }).await??;
    let target = super::worker(app.clone(), move |app| {
        if let Some(target) = &target {
            crate::identity::validate_uuid(&target.root_id).map_err(|_| no_target())?;
            if target.rel_dir.len() > 4096 { return Err(no_target()); }
            jobs::validate_target(&app.state::<AppState>(), target)?;
        }
        Ok(target)
    }).await?;
    super::on_ui(&app, move |app| {
        super::lifecycle::validate_tab(app, &workspace, &tab)?;
        let portal = app.state::<Portal>();
        let mut state = portal.sniffer.lock().unwrap();
        let current = state.targets.get_mut(&tab).filter(|current| current.rev == rev).ok_or_else(stale)?;
        current.destination = target;
        Ok(PortalTargetAck { tab_id: tab, target_rev: rev, selection_seq: seq })
    }).await?
}

#[cfg(windows)]
pub(super) fn invalidate(app: &AppHandle, tab: &str, generation: u64, forget_target: bool) {
    let portal = app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    if state.buckets.get(tab).is_some_and(|bucket| bucket.generation != generation) {
        return;
    }
    if state.challenges.get(tab).is_some_and(|entry| entry.0 == generation) {
        state.challenges.remove(tab);
    }
    if forget_target {
        state.targets.remove(tab);
    }
    if let Some(mut old) = state.buckets.remove(tab) {
        state.ledger.forget(tab, &old.epoch);
        old.bump();
        drop(state);
        emit(app, old.change(tab, false));
    }
}

#[cfg(windows)]
pub(super) fn invalidate_all(app: &AppHandle) {
    let portal = app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    state.targets.clear();
    state.challenges.clear();
    let buckets = std::mem::take(&mut state.buckets);
    for (tab, old) in &buckets {
        state.ledger.forget(tab, &old.epoch);
    }
    drop(state);
    for (tab, mut old) in buckets {
        old.bump();
        emit(app, old.change(&tab, false));
    }
}

fn stale() -> IpcError {
    IpcError::new("sniffer_stale", "浏览页面或资源列表已变化，请重新选择资源。")
}

fn no_target() -> IpcError {
    IpcError::new("sniffer_no_target", "没有可用的保存目录。请先选择素材库和保存目录。")
}
