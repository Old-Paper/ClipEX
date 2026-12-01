// 职责：解析并限制原生 WebView 探针送来的不可信媒体数据。
// 输入：当前控制器令牌、原生消息来源与文本载荷。
// 输出：已校验的页面报告或受限的 MyInstants 用户操作。
use serde::Deserialize;
use url::Url;

use crate::{models::SnifferKind, portal::url_policy};

#[derive(Deserialize)]
pub(super) struct Observation {
    pub key: String,
    pub name: String,
    pub kind: SnifferKind,
    pub label: String,
    pub candidates: Vec<String>,
    pub preview: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Report {
    Media { items: Vec<Observation> },
    Quick { id: String, items: Vec<Observation> },
}

#[derive(Deserialize)]
struct Envelope {
    page: String,
    #[serde(flatten)]
    report: Report,
}

fn url(raw: &str) -> Option<Url> {
    (raw.len() <= 4096)
        .then(|| url_policy::network_url(raw))
        .flatten()
}

impl Observation {
    pub fn normalize(mut self) -> Option<Self> {
        if self.key.is_empty() || self.key.len() > 4096 || self.key.chars().any(char::is_control) {
            return None;
        }
        if self.candidates.is_empty() || self.candidates.len() > 6 {
            return None;
        }
        self.name = self
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(180)
            .collect();
        self.label = self
            .label
            .chars()
            .filter(|c| !c.is_control())
            .take(24)
            .collect();
        self.candidates.retain(|raw| url(raw).is_some());
        self.preview = self.preview.filter(|raw| url(raw).is_some());
        (!self.candidates.is_empty()).then_some(self)
    }
}

fn quick_ok(source: &Url, id: &str, items: &[Observation]) -> bool {
    source.scheme() == "https"
        && source.port_or_known_default() == Some(443)
        && matches!(
            source.host_str(),
            Some("www.myinstants.com" | "myinstants.com")
        )
        && !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && matches!(items, [item] if item.kind == SnifferKind::Audio &&
            matches!(item.candidates.as_slice(), [raw] if url(raw).is_some_and(|target|
                target.origin() == source.origin() && target.path().starts_with("/media/sounds/")
                && target.path().to_ascii_lowercase().ends_with(".mp3"))))
}

pub(super) fn decode(token: &str, text: &str, origin: &Url, current: &Url) -> Option<Report> {
    if text.len() > 192 * 1024 || origin != current {
        return None;
    }
    let (prefix, body) = text.split_once('\n')?;
    if prefix != token {
        return None;
    }
    let envelope: Envelope = serde_json::from_str(body).ok()?;
    if url(&envelope.page).as_ref() != Some(current) {
        return None;
    }
    match &envelope.report {
        Report::Media { items } if items.len() <= 16 => Some(envelope.report),
        Report::Quick { id, items } if quick_ok(current, id, items) => Some(envelope.report),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_checks_token_source_and_current_page() {
        let page = Url::parse("https://example.org/home").unwrap();
        let other = page.join("/new").unwrap();
        let body = format!("token\n{{\"page\":\"{page}\",\"kind\":\"media\",\"items\":[]}}");
        assert!(decode("token", &body, &page, &page).is_some());
        assert!(decode("bad", &body, &page, &page).is_none());
        assert!(decode("token", &body, &page, &other).is_none());
        assert!(decode("token", &body, &other, &other).is_none());
    }

    #[test]
    fn only_myinstants_origin_mp3_can_trigger_quick_download() {
        let fixture = |raw: &str| Observation {
            key: "sample".into(),
            name: "sample".into(),
            kind: SnifferKind::Audio,
            label: "MP3".into(),
            candidates: vec![raw.into()],
            preview: None,
        };
        let page = Url::parse("https://www.myinstants.com/en/instant/example/").unwrap();
        let media = "https://www.myinstants.com/media/sounds/sample.mp3";
        assert!(quick_ok(&page, "button-1", &[fixture(media)]));
        assert!(!quick_ok(
            &page,
            "button-1",
            &[fixture("https://other.org/media/sounds/sample.mp3")]
        ));
        assert!(!quick_ok(
            &page,
            "button-1",
            &[fixture(
                "https://www.myinstants.com:9000/media/sounds/sample.mp3"
            )]
        ));
        assert!(!quick_ok(
            &Url::parse("https://other.org/").unwrap(),
            "button-1",
            &[fixture(media)]
        ));
    }
}
