// 职责：保留单个已握手文档的代次、有界观测与主媒体选择。
// 输入：已匹配原生标签和导航的文档报告及状态查询。
// 输出：只含摘要的快照、受文档绑定的候选和可清除的状态。
use std::{collections::VecDeque, time::Instant};

use url::Url;

use super::{jobs, message::Observation, source_url, stale};
use crate::models::{IpcError, SnifferChange, SnifferItem, SnifferPage};

pub(super) struct Bucket {
    pub generation: u64,
    pub doc: String,
    pub epoch: String,
    pub page: Url,
    pub primary_key: Option<String>,
    pub revision: u32,
    #[cfg(windows)]
    pub input_after: Instant,
    items: VecDeque<Observation>,
    limit_at: Instant,
    limit_used: u16,
}

impl Bucket {
    pub fn new(generation: u64, doc: String, page: Url) -> Self {
        Self {
            generation,
            doc,
            epoch: uuid::Uuid::new_v4().to_string(),
            page,
            primary_key: None,
            revision: 1,
            #[cfg(windows)]
            input_after: Instant::now(),
            items: VecDeque::new(),
            limit_at: Instant::now(),
            limit_used: 0,
        }
    }

    pub fn rate_limit(&mut self) -> bool {
        if self.limit_at.elapsed().as_secs() >= 1 {
            self.limit_at = Instant::now();
            self.limit_used = 0;
        }
        if self.limit_used >= 32 {
            return false;
        }
        self.limit_used += 1;
        true
    }

    pub fn lookup(&self, key: &str) -> Result<&Observation, IpcError> {
        self.items.iter().find(|item| item.key == key).ok_or_else(stale)
    }

    pub fn view(&self, tab: &str) -> SnifferPage {
        SnifferPage {
            tab_id: tab.into(),
            epoch: self.epoch.clone(),
            page: source_url(&self.page),
            revision: self.revision,
            primary_key: self.primary_key.clone(),
            items: self.items.iter().rev().map(|item| SnifferItem {
                key: item.key.clone(),
                name: jobs::clean_name(&item.name),
                label: item.label.clone(),
                kind: item.kind,
                preview: item.preview.is_some(),
            }).collect(),
        }
    }

    pub fn change(&self, tab: &str, present: bool) -> SnifferChange {
        SnifferChange {
            tab_id: tab.into(),
            epoch: self.epoch.clone(),
            revision: self.revision,
            page: present.then(|| self.view(tab)),
        }
    }

    pub fn clear(&mut self) {
        self.epoch = uuid::Uuid::new_v4().to_string();
        #[cfg(windows)]
        { self.input_after = Instant::now(); }
        self.primary_key = None;
        self.items.clear();
        self.bump();
    }

    pub fn bump(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    pub fn observe(&mut self, items: Vec<Observation>) -> bool {
        let mut changed = false;
        for item in items {
            if let Some(index) = self.items.iter().position(|known| known.key == item.key) {
                if self.items[index] == item && item.role.as_deref() != Some("played") {
                    continue;
                }
                self.items.remove(index);
            } else if self.items.len() == 200 {
                if let Some(removed) = self.items.pop_front() {
                    if self.primary_key.as_deref() == Some(&removed.key) {
                        self.primary_key = None;
                    }
                }
            }
            self.items.push_back(item);
            changed = true;
        }
        self.touch(changed)
    }

    pub fn primary(&mut self, key: Option<String>) -> bool {
        let changed = self.primary_key != key
            && key.as_deref().is_none_or(|key| self.lookup(key).is_ok());
        if changed {
            self.primary_key = key;
        }
        self.touch(changed)
    }

    fn touch(&mut self, changed: bool) -> bool {
        if changed {
            self.bump();
        }
        changed
    }
}
