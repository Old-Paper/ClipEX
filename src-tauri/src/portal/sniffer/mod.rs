// 职责：管理每页嗅探资源、当前保存目标与主窗口通知。
// 输入：原生文档变化、已通过来源验证的探针报告及主窗口选择。
// 输出：上限 200 项的媒体快照和受代次约束的下载选择。
mod jobs;
mod message;
#[cfg(windows)]
pub(super) mod native;
mod transport;

use std::collections::VecDeque;

use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::sync::Semaphore;
use url::Url;

use super::Portal;
use crate::models::{IpcError, PortalDestination, SnifferItem, SnifferPage};
use message::Observation;

pub(crate) use jobs::{download, preview};

pub(super) struct Sniffer {
    page: Option<Url>,
    epoch: String,
    revision: u32,
    items: VecDeque<Observation>,
    target: Option<PortalDestination>,
    jobs: std::sync::Arc<Semaphore>,
    queued: std::sync::Arc<Semaphore>,
    previews: std::sync::Arc<Semaphore>,
}

impl Default for Sniffer {
    fn default() -> Self {
        Self {
            page: None,
            epoch: String::new(),
            revision: 0,
            items: VecDeque::new(),
            target: None,
            jobs: Semaphore::new(3).into(),
            queued: Semaphore::new(32).into(),
            previews: Semaphore::new(2).into(),
        }
    }
}

fn epoch() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Sniffer {
    fn reset(&mut self, page: Option<Url>) {
        self.epoch = epoch();
        self.page = page;
        self.items.clear();
    }

    fn view(&self) -> Option<SnifferPage> {
        let page = self.page.as_ref()?;
        Some(SnifferPage {
            epoch: self.epoch.clone(),
            page: source_url(page),
            revision: self.revision,
            items: self
                .items
                .iter()
                .rev()
                .map(|item| SnifferItem {
                    key: item.key.clone(),
                    name: jobs::clean_name(&item.name),
                    label: item.label.clone(),
                    kind: item.kind,
                    preview: item.preview.is_some(),
                })
                .collect(),
        })
    }

    fn changed(&mut self, app: &AppHandle) {
        self.revision = self.revision.wrapping_add(1);
        let _ = app.emit_to(
            EventTarget::webview_window("main"),
            "portal-sniffer-changed",
            self.view(),
        );
    }

    fn lookup(&self, epoch: &str, key: &str) -> Result<&Observation, IpcError> {
        if self.epoch != epoch {
            return Err(stale());
        }
        self.items
            .iter()
            .find(|item| item.key == key)
            .ok_or_else(stale)
    }
}

fn source_url(page: &Url) -> String {
    let mut source = page.clone();
    source.set_fragment(None);
    source.set_query(None);
    source.into()
}

pub(crate) fn view(app: &AppHandle) -> Option<SnifferPage> {
    app.state::<Portal>().sniffer.lock().unwrap().view()
}

pub(crate) fn clear(app: &AppHandle, epoch: &str) -> Result<(), IpcError> {
    let portal = app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    if state.epoch != epoch || state.page.is_none() {
        return Err(stale());
    }
    let page = state.page.clone();
    state.reset(page);
    state.changed(app);
    Ok(())
}

pub(crate) fn quick_target(
    app: &AppHandle,
    target: Option<PortalDestination>,
) -> Result<(), IpcError> {
    if let Some(target) = &target {
        crate::identity::validate_uuid(&target.root_id).map_err(|_| no_target())?;
        if target.rel_dir.len() > 4096 {
            return Err(no_target());
        }
    }
    app.state::<Portal>().sniffer.lock().unwrap().target = target;
    Ok(())
}

#[cfg(windows)]
pub(super) fn invalidate(app: &AppHandle, forget_target: bool) {
    let portal = app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    if forget_target {
        state.target = None;
    }
    if state.page.is_some() {
        state.reset(None);
        state.changed(app);
    }
}

#[cfg(windows)]
fn observe(app: &AppHandle, page: Url, batch: Vec<Observation>) {
    let portal = app.state::<Portal>();
    let mut state = portal.sniffer.lock().unwrap();
    let mut changed = state.page.as_ref() != Some(&page);
    if changed {
        state.reset(Some(page));
    }
    for item in batch.into_iter().filter_map(Observation::normalize) {
        let index = state.items.iter().position(|known| known.key == item.key);
        if let Some(index) = index {
            let previous = &mut state.items[index];
            if previous.candidates == item.candidates
                && previous.preview == item.preview
                && previous.label == item.label
                && previous.name == item.name
                && previous.kind == item.kind
            {
                continue;
            }
            *previous = item;
        } else {
            if state.items.len() == 200 {
                state.items.pop_front();
            }
            state.items.push_back(item);
        }
        changed = true;
    }
    if changed {
        state.changed(app);
    }
}

fn stale() -> IpcError {
    IpcError::new(
        "sniffer_stale",
        "浏览页面或资源列表已变化，请重新选择资源。",
    )
}

fn no_target() -> IpcError {
    IpcError::new("sniffer_target", "请选择当前已挂载素材库内的有效保存目录。")
}
