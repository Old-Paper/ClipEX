// 职责：验证 Pixabay 弹窗快照，并将回填关联到单次已接管的媒体下载。
// 输入：原生下载的素材编号、当前页、只读弹窗字段。
// 输出：经过清洗的作者及详情页，和随下载流转的回填状态。
use std::sync::Mutex;

use serde::Deserialize;
use url::Url;

use super::metadata;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct ModalProbe {
    pub author: String,
    pub source_url: String,
    pub routes: Vec<CertificateRoute>,
}

#[derive(Deserialize)]
pub(crate) struct CertificateRoute {
    pub href: String,
    pub dialog: bool,
    #[serde(default)]
    pub labeled: bool,
}

#[derive(Debug)]
pub struct PixabayDownload {
    pub(super) source_id: String,
    pub(super) progress: Mutex<Progress>,
}

#[derive(Debug, Default)]
pub(super) struct Progress {
    pub author: String,
    pub source_url: String,
    pub filed: Option<(String, String)>,
    pub tags: super::pixabay_tags::Tags,
}

impl ModalProbe {
    pub(crate) fn matches(&self, page: &Url, id: &str) -> bool {
        self.source_url.is_empty()
            || metadata::pixabay_page(&self.source_url, false).is_some_and(|url| {
                url.origin() == page.origin() && metadata::pixabay_id(&url) == Some(id)
            })
    }

    pub(crate) fn certificate_route(&self, page: &Url, id: &str) -> Option<(Url, bool)> {
        if !self.matches(page, id) {
            return None;
        }
        self.routes
            .iter()
            .filter_map(|route| {
                super::pixabay_auto::cert_url(page, &route.href, id, route.dialog)
                    .map(|url| (route, url))
            })
            .max_by_key(|(route, _)| (route.dialog, route.labeled))
            .map(|(route, url)| (url, route.dialog))
    }
}

impl PixabayDownload {
    pub fn new(source_id: String) -> Self {
        Self {
            source_id,
            progress: Mutex::default(),
        }
    }

    /// Validate a certificate route from the same snapshot used for modal backfill.
    pub fn certificate_url(&self, page: &Url, raw: &str) -> Option<Url> {
        serde_json::from_str::<ModalProbe>(raw)
            .ok()?
            .certificate_route(page, self.source_id())
            .map(|(url, _)| url)
    }

    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    pub(super) fn details(&self, page: &Url, raw: &str) -> (String, String) {
        let Ok(probe) = serde_json::from_str::<ModalProbe>(raw) else {
            return (String::new(), String::new());
        };
        if !probe.matches(page, self.source_id()) {
            return (String::new(), String::new());
        }
        let url = metadata::pixabay_page(&probe.source_url, false)
            .filter(|url| url.origin() == page.origin())
            .filter(|url| metadata::pixabay_id(url) == Some(self.source_id()))
            .and_then(|url| metadata::rights_url(&url))
            .unwrap_or_default();
        (metadata::clean_author(&probe.author), url)
    }
}
