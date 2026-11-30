// 职责：只读提取和清理素材页的归档候选元数据。
// 输入：有限选择器产生的脚本结果及 WebView2 页面 URL。
// 输出：大小受限、与原下载页面关联的可选元数据。
use crate::portal::transfer::PageMetadata;
use serde::Deserialize;

const MAX_METADATA_JSON: usize = 32 * 1024;

pub(super) const READ_PAGE: &str = include_str!("webview_metadata.js");

#[derive(Deserialize)]
struct Snapshot {
    url: String,
    #[serde(flatten)]
    metadata: PageMetadata,
}

pub(super) fn clean(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn metadata(raw: &str, source: &str) -> Option<PageMetadata> {
    if raw.len() > MAX_METADATA_JSON {
        return None;
    }
    let parsed: Snapshot = serde_json::from_str(raw).ok()?;
    if parsed.url != source {
        return None;
    }
    let mut meta = parsed.metadata;
    meta.title = clean(&meta.title, 240);
    meta.og_title = clean(&meta.og_title, 240);
    meta.author = crate::portal::metadata::clean_author(&meta.author);
    meta.license_url = crate::models::validate_source_url(&meta.license_url)
        .map(|u| u.to_string())
        .unwrap_or_default();
    let mut tags = Vec::<String>::new();
    for tag in meta.tags.into_iter().take(32) {
        let tag = clean(&tag, 80);
        if !tag.is_empty()
            && !tags
                .iter()
                .any(|previous| previous.to_lowercase() == tag.to_lowercase())
        {
            tags.push(tag);
            if tags.len() == 8 {
                break;
            }
        }
    }
    meta.tags = tags;
    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_metadata_is_bounded_and_tied_to_the_download_source() {
        let source = "https://example.org/clip";
        let raw = serde_json::json!({
            "url": source,
            "title": "Title\n",
            "og_title": "a".repeat(320),
            "author": " A\u{202e}uthor ",
            "license_url": "file:///private",
            "tags": ["one", "one", "two", "three", "four", "five", "ignored"],
        });
        let result = metadata(&raw.to_string(), source).unwrap();
        assert_eq!(result.title, "Title");
        assert_eq!(result.og_title.len(), 240);
        assert_eq!(result.author, "Author");
        assert!(result.license_url.is_empty());
        assert_eq!(
            result.tags,
            ["one", "two", "three", "four", "five", "ignored"]
        );
        assert!(metadata(&raw.to_string(), "https://example.org/other").is_none());
        assert!(metadata(&" ".repeat(MAX_METADATA_JSON + 1), source).is_none());
    }
}
