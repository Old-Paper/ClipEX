// 职责：校验 Pixabay 标签来源，清洗并增量合并有界细分标签。
// 输入：当前下载页与编号、同源详情候选和只读标签快照。
// 输出：稳定的归档标签和至多一次的详情兜底请求。
use serde::Deserialize;
use url::Url;

use super::{metadata, pixabay_modal::PixabayDownload};
use crate::db::tags::normalize_tag;

const LIMIT: usize = 8;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct TagSnapshot {
    pub tags: Vec<String>,
    pub tag_source_url: String,
}

#[derive(Debug, Default)]
pub(super) struct Tags {
    pub native: Vec<String>,
    pub silent_tags: bool,
    requested: bool,
}

pub fn clean(values: &[String]) -> Vec<String> {
    let mut tags = Vec::new();
    for raw in values.iter().take(64) {
        let tag = metadata::clean_author(raw).to_lowercase();
        if tag.chars().count() > 64 || tag.contains(['/', '\\', '<', '>']) {
            continue;
        }
        let noise = tag.replace(['-', '_', '‑', '–', '—'], " ");
        let noise = noise.split_whitespace().collect::<Vec<_>>().join(" ");
        if matches!(
            noise.as_str(),
            "pixabay"
                | "free download"
                | "free"
                | "free downloads"
                | "royalty free"
                | "no royalties"
                | "no copyright"
                | "copyright free"
                | "public domain"
                | "creative commons"
                | "pixabay license"
                | "pixabay content license"
                | "free stock"
                | "stock"
                | "music"
                | "audio"
                | "sound"
                | "sound effect"
                | "sound effects"
                | "sfx"
                | "photo"
                | "photos"
                | "image"
                | "images"
                | "video"
                | "videos"
                | "免费"
                | "免费下载"
                | "免费素材"
                | "免版税"
                | "免版权"
                | "无版权"
                | "版权免费"
                | "公共领域"
                | "知识共享"
                | "素材"
                | "音乐"
                | "音频"
                | "声音"
                | "音效"
                | "声音效果"
                | "图片"
                | "图像"
                | "照片"
                | "摄影"
                | "插画"
                | "插图"
                | "矢量"
                | "矢量图"
                | "视频"
                | "动图"
                | "免费音乐"
                | "免费音效"
                | "免费图片"
                | "免费视频"
                | "free music"
                | "stock music"
                | "free sound effects"
                | "illustrations"
                | "vectors"
                | "gifs"
        ) {
            continue;
        }
        if let Ok(Some(tag)) = normalize_tag(&tag) {
            if !tags.contains(&tag) {
                tags.push(tag);
                if tags.len() == LIMIT {
                    break;
                }
            }
        }
    }
    tags
}

pub(super) fn merge(target: &mut Vec<String>, tags: &[String], limit: usize) -> bool {
    let old = target.len();
    for tag in tags {
        if target.len() >= limit {
            break;
        }
        if !target.iter().any(|prior| prior.to_lowercase() == *tag) {
            target.push(tag.clone());
        }
    }
    target.len() != old
}

pub(crate) fn detail(page: &Url, source: &str, id: &str, mock: bool) -> Option<Url> {
    let origin = metadata::pixabay_page(page.as_str(), mock)?;
    let mut url = metadata::pixabay_page(source, mock)?;
    let slug = url
        .path()
        .strip_suffix('/')
        .unwrap_or(url.path())
        .rsplit('/')
        .next()?;
    if origin.origin() != url.origin()
        || metadata::pixabay_id(&url) != Some(id)
        || !slug
            .rsplit_once('-')
            .is_some_and(|(title, suffix)| !title.is_empty() && suffix == id)
    {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

impl PixabayDownload {
    pub fn claim_tag_detail(&self, page: &Url, source: &str, mock: bool) -> Option<Url> {
        if metadata::pixabay_id(page).is_some() {
            return None;
        }
        let url = detail(page, source, self.source_id(), mock)?;
        let mut progress = self.progress.lock().unwrap();
        if progress.tags.requested || !progress.tags.native.is_empty() {
            return None;
        }
        progress.tags.requested = true;
        Some(url)
    }
}
