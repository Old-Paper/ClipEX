// 职责：把自动证书下载限制在确认过的 Pixabay 同源素材入口。
// 输入：当前素材页、下载地址与隔离回环状态。
// 输出：可自动吸收的证书链接；其他下载继续按正常规则处理。
use url::Url;

use super::{metadata, url_policy};

#[cfg(windows)]
pub(super) fn asset<'a>(
    site: &crate::models::PortalSite,
    source: &'a Url,
    filename: &'a str,
    mock: bool,
) -> Option<&'a str> {
    if !metadata::is_pixabay(site, source.as_str(), mock) {
        return None;
    }
    metadata::pixabay_download_id(source, filename)
}

pub(super) fn same_origin(source: &Url, raw: &str) -> Option<Url> {
    let url = url_policy::network_url(raw)?;
    (url.origin() == source.origin() && url.fragment().is_none()).then_some(url)
}

fn locale_prefix<'a>(url: &'a Url, parts: &[&str]) -> Option<&'a str> {
    let raw = url.path().split('/').nth(1)?;
    (!raw.is_empty() && parts.first().copied() != Some(raw)).then_some(raw)
}

pub(super) fn cert_url(source: &Url, raw: &str, id: &str, dialog: bool) -> Option<Url> {
    metadata::pixabay_page(source.as_str(), true)?;
    let url = same_origin(source, raw)?;
    let segments = metadata::ids::pixabay_parts(&url)?;
    let source_parts = metadata::ids::pixabay_parts(source)?;
    let prefix = locale_prefix(&url, &segments);
    let mut ids = url.query_pairs().filter(|(key, _)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "id" | "asset_id" | "media_id" | "image_id" | "video_id" | "audio_id"
        )
    });
    let query_id = ids.next().map(|(_, value)| value);
    if query_id.as_deref().is_some_and(|candidate| candidate != id) || ids.next().is_some() {
        return None;
    }
    let is_marker = |segment: &str| {
        segment.split(['-', '_', '.']).any(|word| {
            word.eq_ignore_ascii_case("certificate") || word.eq_ignore_ascii_case("license")
        })
    };
    let detail_id = match segments.as_slice() {
        [category, slug, marker] if is_marker(marker) => {
            metadata::ids::pixabay_path_id(category, slug)
        }
        _ => None,
    };
    let endpoint = match segments.as_slice() {
        [marker, ..] if is_marker(marker) => true,
        ["download" | "downloads" | "accounts-api", marker, ..] => is_marker(marker),
        [category, "download" | "downloads", marker, ..] => {
            metadata::ids::is_pixabay_category(category) && is_marker(marker)
        }
        _ => false,
    };
    // A short first segment can also name a site section. Generic endpoints
    // only accept EN/ZH or the locale of the current category page.
    let valid_prefix = prefix.is_none_or(|prefix| {
        let reserved = ["user", "help"]
            .iter()
            .any(|s| prefix.eq_ignore_ascii_case(s));
        !reserved
            && (detail_id.is_some()
                || ["en", "zh"].iter().any(|s| prefix.eq_ignore_ascii_case(s))
                || (locale_prefix(source, &source_parts) == Some(prefix)
                    && source_parts
                        .first()
                        .is_some_and(|part| metadata::ids::is_pixabay_category(part))))
    });
    if !valid_prefix
        || (!endpoint && detail_id.is_none())
        || metadata::pixabay_id(source).is_some_and(|source_id| source_id != id)
    {
        return None;
    }
    let mut route_ids = detail_id
        .into_iter()
        .chain(segments.iter().flat_map(|part| {
            let stem = part.strip_suffix(".txt").unwrap_or(part);
            let numbers = part.split(['-', '_', '.']).filter_map(metadata::numeric_id);
            if is_marker(part) {
                numbers.collect::<Vec<_>>()
            } else {
                metadata::numeric_id(stem).into_iter().collect()
            }
        }));
    let first = route_ids.next();
    if first.is_some_and(|candidate| candidate != id) || route_ids.any(|candidate| candidate != id)
    {
        return None;
    }
    (first.is_some() || query_id.is_some() || dialog).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn certificate_links_are_same_origin_and_bound_to_the_current_asset() {
        let page = Url::parse("https://pixabay.com/zh/sound-effects/whoosh-642017/").unwrap();
        for route in [
            "https://pixabay.com/license/certificate/642017",
            "https://pixabay.com/zh/sound-effects/whoosh-642017/certificate/",
            "https://pixabay.com/accounts-api/download-license/?audio_id=642017",
            "https://pixabay.com/download/pixabay-license-642017.txt",
        ] {
            assert!(cert_url(&page, route, "642017", false).is_some(), "{route}");
        }
        for route in [
            "https://pixabay.com/user/license/?id=642017",
            "https://pixabay.com/help/license/642017/",
            "https://pixabay.com/zh/help/license/642017/",
            "https://pixabay.com/help/sound-effects/whoosh-642017/certificate/",
            "https://pixabay.com/zh/accounts/license/642017/",
            "https://pixabay.com/zh/users/license/642017/",
            "https://pixabay.com/license/certificate/642019",
            "https://pixabay.com/license/certificate/642017?id=642019",
            "https://pixabay.com/license/certificate/642017?id=642017&id=642017",
            "https://pixabay.com/zh/service/license/?id=642017",
            "https://pixabay.com/download/642017",
            "https://pixabay.com/license/certificate/1642017",
            "https://www.pixabay.com/license/certificate/642017",
            "https://pixabay.com.example.org/license/certificate/642017",
        ] {
            for dialog in [false, true] {
                assert!(
                    cert_url(&page, route, "642017", dialog).is_none(),
                    "{route}"
                );
            }
        }
    }
}
