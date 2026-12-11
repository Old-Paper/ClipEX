// 职责：保守推断来源、授权建议与可归档媒体元数据。
// 输入：浏览器来源与下载文件名。
// 输出：归档选项与已验证的素材来源标识。
use std::path::Path;

use url::{Host, Url};

use super::{sites, transfer::PageMetadata, url_policy};
use crate::{
    db::tags::normalize_tag,
    folders::paths::name,
    media::probe::classify,
    models::{
        validate_source_url, IpcError, LicenseStatus, MediaType, PortalDownloadView, PortalSite,
    },
};

#[path = "metadata_ids.rs"]
pub(super) mod ids;
#[path = "metadata_kind.rs"]
mod kind;
pub(super) use ids::numeric_id;
use ids::{freepd_id, id_for};

pub const MAX_TAGS: usize = 8;

pub fn derive(
    site: &PortalSite,
    page_url: &str,
    suggested_name: &str,
    meta: &PageMetadata,
    mock: bool,
) -> Result<PortalDownloadView, IpcError> {
    name(suggested_name).map_err(|_| IpcError::new("portal_bad_name", "下载文件名无效。"))?;
    let path = Path::new(suggested_name);
    let (media_type, extension) = classify(path);
    if media_type == MediaType::Other {
        return Err(IpcError::new(
            "portal_unsupported",
            "仅支持受认可的媒体或 Pixabay 授权证书。",
        ));
    }
    let builtin = sites::normalize_builtin(&site.id);
    let page = source_page(page_url, mock);
    let verified = page.as_ref().is_some_and(|url| {
        if mock && is_mock(url) {
            return true;
        }
        if site.id == "pixabay" {
            return is_pixabay_origin(url);
        }
        Url::parse(builtin.as_ref().unwrap_or(site).url.as_str())
            .is_ok_and(|home| sites::same_site(url, &home))
    });
    let site_id = builtin
        .as_ref()
        .filter(|_| verified)
        .map(|site| site.id.as_str());
    let page = page.as_ref().filter(|_| verified);
    let source_asset_id = match (site_id, page) {
        (Some("freepd"), Some(page)) => freepd_id(page).unwrap_or_default(),
        (Some("pixabay"), Some(page)) => pixabay_download_id(page, suggested_name)
            .unwrap_or_default()
            .to_owned(),
        (Some(site), Some(page)) => id_for(site, page).unwrap_or_default().to_owned(),
        _ => String::new(),
    };
    let content_kind = kind::classify(site_id, page, &meta.content_hint, media_type);
    let source_url = page
        .filter(|url| site_id != Some("pixabay") || pixabay_id(url).is_some())
        .filter(|url| validate_source_url(url.as_str()).is_ok())
        .and_then(rights_url)
        .unwrap_or_default();
    let (license_status, license_label) = match (verified, builtin.as_ref()) {
        (true, Some(site)) => license(&site.id, &meta.license_url),
        _ => (LicenseStatus::Unverified, ""),
    };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stem = clean_stem(
        stem,
        builtin.as_ref().filter(|_| verified),
        &source_asset_id,
    );
    let mut tags = Vec::<String>::new();
    for raw in meta.tags.iter().take(32) {
        let raw = clean_author(raw);
        if raw.chars().count() > 64 || raw.contains(['/', '\\']) {
            continue;
        }
        if let Ok(Some(tag)) = normalize_tag(&raw) {
            if !tags
                .iter()
                .any(|previous| previous.to_lowercase() == tag.to_lowercase())
            {
                tags.push(tag);
                if tags.len() == MAX_TAGS {
                    break;
                }
            }
        }
    }
    if let Some(tag) = kind::tag(content_kind).filter(|tag| !tags.iter().any(|t| t == tag)) {
        tags.push(tag.to_owned());
    }
    Ok(PortalDownloadView {
        id: String::new(),
        stem,
        extension: format!(".{extension}"),
        media_type,
        content_kind,
        source_platform: builtin
            .as_ref()
            .map_or_else(|| single_line(&site.name, 128), |site| site.id.clone()),
        source_asset_id,
        source_url,
        author_name: clean_author(&meta.author),
        license_status,
        license_label: license_label.into(),
        tags,
        has_certificate: false,
    })
}

fn single_line(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

pub(super) fn clean_author(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(256)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

pub(super) fn rights_url(page: &Url) -> Option<String> {
    let mut page = page.clone();
    page.set_query(None);
    page.set_fragment(None);
    validate_source_url(page.as_str())
        .ok()
        .map(|url| url.into())
}

fn source_page(raw: &str, mock: bool) -> Option<Url> {
    if mock {
        if let Some(url) = url_policy::network_url(raw).filter(is_mock) {
            return Some(url);
        }
    }
    url_policy::public_https(raw)
}

fn is_mock(url: &Url) -> bool {
    url.scheme() == "http"
        && matches!(url.host(), Some(Host::Ipv4(ip)) if ip.octets() == [127, 0, 0, 1])
}

fn is_pixabay_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("pixabay.com")
        && url.port_or_known_default() == Some(443)
}

pub(super) fn pixabay_page(raw: &str, mock: bool) -> Option<Url> {
    let url = source_page(raw, mock)?;
    ((mock && is_mock(&url)) || is_pixabay_origin(&url)).then_some(url)
}

pub(super) fn pixabay_id(url: &Url) -> Option<&str> {
    id_for("pixabay", url)
}

pub(super) fn pixabay_download_id<'a>(page: &'a Url, filename: &'a str) -> Option<&'a str> {
    pixabay_id(page).or_else(|| ids::pixabay_filename_id(filename))
}

pub(super) fn is_pixabay(site: &PortalSite, page_url: &str, mock: bool) -> bool {
    site.id == "pixabay" && pixabay_page(page_url, mock).is_some()
}

fn clean_stem(stem: &str, site: Option<&PortalSite>, id: &str) -> String {
    if let Some(site) = site {
        let prefixed = stem
            .get(..site.id.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(&site.id));
        let rest = stem.get(site.id.len()..).and_then(|s| s.strip_prefix('-'));
        if let (true, Some((prefix, title))) = (prefixed, rest.and_then(|s| s.split_once('-'))) {
            let trusted_prefix = if id.is_empty() {
                numeric_id(prefix).is_some()
            } else {
                prefix == id
            };
            if trusted_prefix && name(title).is_ok() {
                return title.to_owned();
            }
        }
        if !id.is_empty() {
            if let Some((title, suffix)) = stem.rsplit_once('-') {
                if suffix == id && name(title).is_ok() {
                    return title.to_owned();
                }
            }
        }
    }
    stem.to_owned()
}

fn license(site: &str, raw: &str) -> (LicenseStatus, &'static str) {
    use LicenseStatus::{AttributionRequired, RoyaltyFree, Unverified};
    match site {
        "pixabay" => (RoyaltyFree, "Pixabay Content License"),
        "pexels" => (RoyaltyFree, "Pexels License"),
        "mixkit" => (RoyaltyFree, "Mixkit License"),
        "freepd" => (RoyaltyFree, "FreePD"),
        "unsplash" => (RoyaltyFree, "Unsplash License"),
        "openverse" | "freesound" => {
            let Ok(url) = validate_source_url(raw) else {
                return (Unverified, "");
            };
            if !matches!(
                url.host_str(),
                Some("creativecommons.org" | "www.creativecommons.org")
            ) || url.port_or_known_default()
                != if url.scheme() == "https" {
                    Some(443)
                } else {
                    Some(80)
                }
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return (Unverified, "");
            }
            let path = url.path().trim_end_matches('/');
            let path = path.rsplit_once("/deed").map_or(path, |(head, tail)| {
                if tail.is_empty()
                    || (tail.starts_with('.')
                        && tail
                            .bytes()
                            .skip(1)
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
                {
                    head
                } else {
                    path
                }
            });
            match path {
                "/publicdomain/zero/1.0" => (RoyaltyFree, "CC0 1.0"),
                "/publicdomain/mark/1.0" => (RoyaltyFree, "Public Domain Mark 1.0"),
                "/licenses/by/1.0" => (AttributionRequired, "CC BY 1.0"),
                "/licenses/by/2.0" => (AttributionRequired, "CC BY 2.0"),
                "/licenses/by/2.5" => (AttributionRequired, "CC BY 2.5"),
                "/licenses/by/3.0" => (AttributionRequired, "CC BY 3.0"),
                "/licenses/by/4.0" => (AttributionRequired, "CC BY 4.0"),
                _ => (Unverified, ""),
            }
        }
        _ => (Unverified, ""),
    }
}

pub(crate) fn matches_recorded_asset(platform: &str, raw_url: &str, id: &str) -> bool {
    let Ok(page) = validate_source_url(raw_url) else { return false };
    let Some(home) = sites::normalize_builtin(platform).and_then(|site| Url::parse(&site.url).ok()) else {
        return false;
    };
    if !sites::same_site(&page, &home) || page.query().is_some() || page.fragment().is_some() {
        return false;
    }
    if platform == "freepd" {
        freepd_id(&page).as_deref() == Some(id)
    } else {
        id_for(platform, &page).is_some_and(|known_id| known_id == id || (platform == "pixabay" && id.is_empty()))
    }
}

pub fn parse_certificate(text: &str) -> Result<String, IpcError> {
    super::certificate::parse(text.as_bytes(), "", "", None)
        .map(|certificate| certificate.asset_id)
        .map_err(super::certificate::CertificateError::ipc)
}
