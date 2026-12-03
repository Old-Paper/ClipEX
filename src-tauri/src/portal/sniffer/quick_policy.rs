// 职责：限制网页快速保存为两站且同组的可验证媒体。
// 输入：已提交页面与未受信的候选 URL、媒体类型及标识。
// 输出：路由分类和不可降级的候选准入裁决。
use url::Url;

use super::message::{network_url, Observation};
use crate::models::SnifferKind;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum QuickSite {
    MyInstants,
    Pinterest,
}

fn https(url: &Url) -> bool {
    url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none()
}

pub(super) fn site(source: &Url) -> Option<QuickSite> {
    if !https(source) {
        return None;
    }
    let host = source.host_str()?;
    if matches!(host, "myinstants.com" | "www.myinstants.com") {
        return Some(QuickSite::MyInstants);
    }
    let suffix = host.strip_prefix("pinterest.").or_else(|| host.split_once(".pinterest.").and_then(|(base, suffix)| {
        (!base.is_empty() && base.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')).then_some(suffix)
    }))?;
    matches!(suffix, "com" | "com.au" | "com.mx" | "com.br" | "co.uk" | "co.kr" | "ca" | "de" | "fr" | "es" | "it" | "jp" | "nz" | "pt" | "ch" | "at" | "se" | "dk" | "ie" | "cl" | "ph" | "ru" | "vn" | "id")
        .then_some(QuickSite::Pinterest)
}

fn safe_path(path: &str) -> bool {
    let mut bytes = path.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let Some(a) = bytes.next().and_then(|b| char::from(b).to_digit(16)) else { return false; };
            let Some(b) = bytes.next().and_then(|b| char::from(b).to_digit(16)) else { return false; };
            if matches!((a * 16 + b) as u8, 0..=31 | 127 | b'/' | b'\\' | b'.' | b'%') {
                return false;
            }
        }
    }
    !path.split('/').any(|segment| matches!(segment, "." | ".."))
}

pub(super) fn myinstants_mp3(source: &Url, target: &Url) -> bool {
    let Some(name) = target.path().strip_prefix("/media/sounds/") else { return false; };
    site(source) == Some(QuickSite::MyInstants)
        && https(target) && target.origin() == source.origin()
        && safe_path(target.path()) && target.fragment().is_none()
        && name.len() > 4 && !name.contains('/') && name.to_ascii_lowercase().ends_with(".mp3")
}

pub(super) fn myinstants_url(source: &Url, raw: &str) -> bool {
    let path = raw.split_once("://").and_then(|(_, rest)| rest.split_once('/'))
        .map(|(_, path)| path.split(['?', '#']).next().unwrap_or_default());
    path.is_some_and(safe_path) && network_url(raw).is_some_and(|target| myinstants_mp3(source, &target))
}

pub(super) fn pinterest_cdn(target: &Url) -> bool {
    https(target) && target.host_str().is_some_and(|host| host == "pinimg.com" ||
        host.strip_suffix(".pinimg.com").is_some_and(|sub| sub.split('.').all(|part| !part.is_empty())))
}

fn hex(raw: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn image_key(target: &Url) -> Option<String> {
    let parts: Vec<_> = target.path().strip_prefix('/')?.split('/').collect();
    let [size, a, b, c, file] = parts.as_slice() else { return None; };
    let large = size.split_once('x').is_some_and(|(width, height)| {
        width.parse::<u32>().is_ok_and(|w| (200..=9999).contains(&w))
            && (height.is_empty() || height.parse::<u32>().is_ok_and(|h| (200..=9999).contains(&h)))
    });
    let (hash, ext) = file.rsplit_once('.')?;
    (*size == "originals" || large).then_some(())?;
    ([a, b, c].into_iter().all(|x| hex(x, 2, 2)) && hex(hash, 16, 64)
        && matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif"))
        .then(|| format!("{a}/{b}/{c}/{file}").to_ascii_lowercase())
}

fn video_key(target: &Url) -> Option<&str> {
    target.path().split(['/', '.', '_', '-']).find(|part| hex(part, 16, 64))
}

pub(super) fn pinterest_media_url(target: &Url, kind: SnifferKind) -> bool {
    if !pinterest_cdn(target) || !safe_path(target.path()) || target.fragment().is_some() {
        return false;
    }
    match kind {
        SnifferKind::Image => image_key(target).is_some(),
        SnifferKind::Video => target.path().rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(ext.to_ascii_lowercase().as_str(), "mp4" | "m3u8")
        }),
        SnifferKind::Audio => false,
    }
}

pub(super) fn check(source: &Url, item: &Observation) -> bool {
    match site(source) {
        Some(QuickSite::MyInstants) => item.kind == SnifferKind::Audio &&
            matches!(item.candidates.as_slice(), [url] if myinstants_url(source, url)),
        Some(QuickSite::Pinterest) => {
            let mut group = None;
            let mut hls = false;
            !item.candidates.is_empty() && item.candidates.iter().all(|raw| {
                let Some(target) = network_url(raw).filter(|url| pinterest_media_url(url, item.kind)) else { return false; };
                let key = match item.kind {
                    SnifferKind::Image => image_key(&target),
                    SnifferKind::Video => {
                        let was_hls = hls;
                        hls = target.path().rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("m3u8"));
                        if was_hls && !hls { return false; }
                        video_key(&target).map(str::to_ascii_lowercase)
                    }
                    SnifferKind::Audio => return false,
                };
                if item.candidates.len() == 1 { return true; }
                let Some(key) = key else { return false; };
                group.get_or_insert_with(|| key.clone()) == &key
            })
        }
        None => false,
    }
}
