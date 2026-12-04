// 职责：对原生 WebView 探针的不可信消息执行版本、范围和结构校验。
// 输入：原生发送端、当前顶层地址、控制器令牌与文本载荷。
// 输出：已规范化的握手、媒体观测、主资源选择或网页快速保存请求。
use serde::Deserialize;
use url::{Position, Url};

use crate::{models::SnifferKind, portal::url_policy};

pub(super) const MAX_MESSAGE_BYTES: usize = 192 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    pub key: String,
    pub name: String,
    pub kind: SnifferKind,
    pub label: String,
    pub candidates: Vec<String>,
    pub preview: Option<String>,
    pub pin_id: Option<String>,
    pub media_hash: Option<String>,
    pub role: Option<String>,
}

pub(super) enum Report {
    Hello,
    Media(Vec<Observation>),
    Primary(Option<String>),
    Quick { id: String, item: Observation },
    Status(String),
}

pub(super) struct Message {
    pub doc: String,
    pub nav_nonce: String,
    pub epoch: Option<String>,
    pub report: Report,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Hello,
    Media,
    Primary,
    Quick,
    Status,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    v: u8,
    tab_id: String,
    doc_id: String,
    nav_nonce: String,
    page: String,
    kind: Kind,
    epoch: Option<String>,
    request_id: Option<String>,
    items: Option<Vec<Observation>>,
    primary_key: Option<String>,
    url: Option<String>,
    title: Option<String>,
}

pub(super) fn network_url(raw: &str) -> Option<Url> {
    (raw.len() <= 4096)
        .then(|| url_policy::network_url(raw))
        .flatten()
}

pub(super) fn id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'))
}

fn clean(raw: &str, max: usize) -> String {
    raw.chars().filter(|c| !c.is_control()).take(max).collect()
}

impl Observation {
    fn normalize(mut self) -> Option<Self> {
        if !id(&self.key)
            || [&self.pin_id, &self.media_hash, &self.role]
                .into_iter()
                .flatten()
                .any(|raw| !id(raw))
            || !(1..=6).contains(&self.candidates.len())
            || self.candidates.iter().any(|raw| network_url(raw).is_none())
            || self.preview.as_deref().is_some_and(|raw| network_url(raw).is_none())
        {
            return None;
        }
        self.name = clean(&self.name, 180);
        self.label = clean(&self.label, 24);
        let mut unique = Vec::with_capacity(self.candidates.len());
        for candidate in self.candidates {
            if !unique.contains(&candidate) {
                unique.push(candidate);
            }
        }
        self.candidates = unique;
        Some(self)
    }
}

pub(super) fn same_document(left: &Url, right: &Url) -> bool {
    left[..Position::AfterQuery] == right[..Position::AfterQuery]
}

pub(super) fn decode(token: &str, tab: &str, text: &str, sender: &Url, page: &Url) -> Option<Message> {
    if text.len() > MAX_MESSAGE_BYTES || !same_document(sender, page) {
        return None;
    }
    let (prefix, body) = text.split_once('\n')?;
    if prefix != token {
        return None;
    }
    let wire: Wire = serde_json::from_str(body).ok()?;
    if wire.v != 2
        || wire.tab_id != tab
        || !id(&wire.doc_id)
        || !id(&wire.nav_nonce)
        || !network_url(&wire.page).is_some_and(|claimed| same_document(&claimed, page))
        || wire.epoch.as_deref().is_some_and(|epoch| !id(epoch))
        || wire.primary_key.as_deref().is_some_and(|key| !id(key))
    {
        return None;
    }
    let keys = (wire.items, wire.primary_key, wire.request_id, wire.url, wire.title);
    let report = match (wire.kind, keys) {
        (Kind::Hello, (None, None, None, None, None)) if wire.epoch.is_none() => Report::Hello,
        (Kind::Media, (Some(items), None, None, None, None)) if items.len() <= 16 => {
            Report::Media(items.into_iter().filter_map(Observation::normalize).collect())
        }
        (Kind::Primary, (None, key, None, None, None)) => Report::Primary(key),
        (Kind::Status, (None, None, Some(id), None, None)) if self::id(&id) => Report::Status(id),
        (Kind::Quick, (Some(mut items), None, Some(id), Some(raw), Some(title)))
            if items.len() == 1 && self::id(&id) =>
        {
            let item = items.pop()?.normalize()?;
            if item.candidates.first()? != &raw || item.name != title {
                return None;
            }
            Report::Quick { id, item }
        }
        _ => return None,
    };
    if !matches!(report, Report::Hello) && wire.epoch.is_none() {
        return None;
    }
    Some(Message { doc: wire.doc_id, nav_nonce: wire.nav_nonce, epoch: wire.epoch, report })
}
