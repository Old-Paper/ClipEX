// 职责：裁决标签顺序、代次、激活顺序和 WebView 名额。
// 输入：主窗标签操作、主线程槽位释放及回调身份。
// 输出：有序元数据和确定性的关闭后准入决策。
use crate::models::{IpcError, PortalTabKind, PortalTabView, PortalViewportStatus as Status};

pub(super) const MAX_TABS: usize = 64;
pub(super) const MAX_SLOTS: usize = 6;

pub(super) struct Registry {
    pub epoch: String,
    pub revision: u32,
    pub tabs: Vec<PortalTabView>,
    pub active: Option<String>,
    occupants: Vec<(String, u64, bool)>,
    next_generation: u64,
    seq: u32,
    last_popup: Option<std::time::Instant>,
}

pub(super) enum Admission {
    Reserved(u64),
    Evict(String),
    Wait,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self {
            epoch: uuid(),
            revision: 0,
            tabs: Vec::new(),
            active: None,
            occupants: Vec::new(),
            next_generation: 0,
            seq: 0,
            last_popup: None,
        };
        registry.new_tab().expect("empty registry");
        registry
    }
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub(super) fn stale() -> IpcError {
    IpcError::new("portal_stale", "浏览器标签状态已变更，请重试。")
}

impl Registry {
    pub fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn validate(&self, epoch: &str, tab: Option<&str>) -> Result<(), IpcError> {
        if self.epoch != epoch || tab.is_some_and(|id| self.tab(id).is_none()) {
            return Err(stale());
        }
        Ok(())
    }

    pub fn tab(&self, id: &str) -> Option<&PortalTabView> {
        self.tabs.iter().find(|tab| tab.tab_id == id)
    }

    pub fn tab_mut(&mut self, id: &str) -> Option<&mut PortalTabView> {
        self.tabs.iter_mut().find(|tab| tab.tab_id == id)
    }

    pub fn select(&mut self, id: &str) {
        if self.seq == u32::MAX {
            let mut tabs = self.tabs.iter_mut().collect::<Vec<_>>();
            tabs.sort_by(|a, b| {
                (a.last_active_seq, &a.tab_id).cmp(&(b.last_active_seq, &b.tab_id))
            });
            for (index, tab) in tabs.into_iter().enumerate() {
                tab.last_active_seq = index as u32;
            }
            self.seq = self.tabs.len() as u32;
        }
        self.seq += 1;
        let seq = self.seq;
        self.tab_mut(id).expect("validated tab").last_active_seq = seq;
        self.active = Some(id.to_owned());
        self.changed();
    }

    pub fn new_tab(&mut self) -> Result<PortalTabView, IpcError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(IpcError::new(
                "portal_tab_limit",
                "最多打开 64 个网页标签。",
            ));
        }
        let id = uuid();
        self.tabs.push(PortalTabView {
            tab_id: id.clone(),
            title: "新标签页".into(),
            ..Default::default()
        });
        self.select(&id);
        Ok(self.tabs.last().unwrap().clone())
    }

    pub fn forget(&mut self, id: &str) {
        let index = self.tabs.iter().position(|tab| tab.tab_id == id).unwrap();
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_tab().expect("empty registry");
        } else if self.active.as_deref() == Some(id) {
            let next = self.tabs[index.min(self.tabs.len() - 1)].tab_id.clone();
            self.select(&next);
        }
        self.changed();
    }

    pub fn admit(&mut self, id: &str) -> Admission {
        if self.occupants.iter().any(|(tab, _, _)| tab == id) {
            return Admission::Wait;
        }
        if self.occupants.len() >= MAX_SLOTS {
            if self.occupants.iter().any(|(_, _, closing)| *closing) {
                return Admission::Wait;
            }
            let victim = self
                .occupants
                .iter()
                .filter(|(tab, _, _)| self.active.as_ref() != Some(tab))
                .filter_map(|(tab, _, _)| self.tab(tab))
                .min_by_key(|tab| (tab.last_active_seq, &tab.tab_id));
            return victim.map_or(Admission::Wait, |tab| Admission::Evict(tab.tab_id.clone()));
        }
        self.next_generation = self
            .next_generation
            .checked_add(1)
            .expect("slot generation exhausted");
        self.occupants
            .push((id.into(), self.next_generation, false));
        Admission::Reserved(self.next_generation)
    }

    pub fn matches(&self, epoch: &str, id: &str, generation: u64) -> bool {
        self.epoch == epoch
            && self
                .occupants
                .iter()
                .any(|(tab, gen, closing)| !closing && tab == id && *gen == generation)
    }

    pub fn begin_close(&mut self, id: &str, status: Status) {
        if let Some((_, _, closing)) = self.occupants.iter_mut().find(|(tab, _, _)| tab == id) {
            *closing = true;
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.suspended = tab.kind == PortalTabKind::Web && status != Status::Error;
            tab.status = status;
            tab.can_go_back = false;
            tab.can_go_forward = false;
        }
        self.changed();
    }

    pub fn finish_close(&mut self, generation: u64) {
        self.occupants
            .retain(|(_, gen, closing)| *gen != generation || !closing);
    }

    pub fn popup(&mut self) -> bool {
        let now = std::time::Instant::now();
        if self
            .last_popup
            .is_some_and(|time| now.duration_since(time) < std::time::Duration::from_secs(1))
        {
            return false;
        }
        self.last_popup = Some(now);
        true
    }

    pub fn release(&mut self) {
        self.epoch = uuid();
        self.active = None;
        self.changed();
    }
}
