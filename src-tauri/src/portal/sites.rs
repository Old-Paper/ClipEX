// 职责：提供内置素材网和自定义站点的信任入口。
// 输入：固定站点 ID 或用户输入的站点名称及 URL。
// 输出：经过校验的 HTTPS 站点，不含凭据、内部 URL 或本地路径。
use url::Url;

use super::url_policy;
use crate::models::{IpcError, PortalSite};

const PIXABAY_ZH: &str = "https://pixabay.com/zh/";
const BUILTINS: [(&str, &str, &str); 9] = [
    ("pixabay", "Pixabay", "https://pixabay.com/"),
    ("pexels", "Pexels", "https://www.pexels.com/"),
    ("mixkit", "Mixkit", "https://mixkit.co/"),
    ("freesound", "Freesound", "https://freesound.org/"),
    ("freepd", "FreePD", "https://freepd.com/"),
    ("unsplash", "Unsplash", "https://unsplash.com/"),
    ("openverse", "Openverse", "https://openverse.org/"),
    ("myinstants", "MyInstants", "https://www.myinstants.com/en/index/us/"),
    ("pinterest", "Pinterest", "https://www.pinterest.com/"),
];

pub fn builtins() -> Vec<PortalSite> {
    BUILTINS.into_iter().map(site).collect()
}

pub fn normalize_builtin(id: &str) -> Option<PortalSite> {
    BUILTINS.into_iter().find(|entry| entry.0 == id).map(site)
}

pub fn builtin_for_open(requested: &PortalSite) -> Option<PortalSite> {
    let mut builtin = normalize_builtin(&requested.id)?;
    if builtin.id == "pixabay" && requested.url == PIXABAY_ZH {
        builtin.url = PIXABAY_ZH.to_owned();
    }
    Some(builtin)
}

fn site((id, name, url): (&str, &str, &str)) -> PortalSite {
    PortalSite {
        id: id.to_owned(),
        name: name.to_owned(),
        url: url.to_owned(),
    }
}

pub fn validate_custom_url(raw: &str) -> Result<Url, IpcError> {
    url_policy::public_https(raw).ok_or_else(|| {
        IpcError::new(
            "portal_invalid_url",
            "素材网站点必须使用有效的公开 HTTPS 地址。",
        )
    })
}

pub fn validate_custom(mut site: PortalSite) -> Result<PortalSite, IpcError> {
    let invalid = || IpcError::new("portal_invalid_site", "自定义站点名称或标识无效。");
    let name = site.name.trim();
    if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
        return Err(invalid());
    }
    if site.id.is_empty() {
        site.id = format!("custom-{}", uuid::Uuid::new_v4());
    }
    if !site.id.starts_with("custom-")
        || site.id.len() <= "custom-".len()
        || site.id.len() > 64
        || !site
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(invalid());
    }
    site.name = name.to_owned();
    site.url = validate_custom_url(&site.url)?.to_string();
    Ok(site)
}

pub(super) fn same_site(url: &Url, home: &Url) -> bool {
    let trim_www = |host: Option<&str>| host.unwrap_or_default().to_owned();
    let left = trim_www(url.host_str());
    let right = trim_www(home.host_str());
    !left.is_empty()
        && url.scheme() == home.scheme()
        && url.port_or_known_default() == home.port_or_known_default()
        && left.strip_prefix("www.").unwrap_or(&left)
            == right.strip_prefix("www.").unwrap_or(&right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixabay_defaults_to_english_and_only_recognizes_the_two_fixed_homes() {
        let mut site = normalize_builtin("pixabay").unwrap();
        assert_eq!(site.url, "https://pixabay.com/");
        assert!(builtins()
            .iter()
            .any(|entry| entry.id == site.id && entry.url == site.url));
        for (request, expected) in [
            (PIXABAY_ZH, PIXABAY_ZH),
            ("https://pixabay.com/", "https://pixabay.com/"),
            ("https://pixabay.com/zh/?next=abc", "https://pixabay.com/"),
            (
                "https://pixabay.com.example.org/zh/",
                "https://pixabay.com/",
            ),
        ] {
            site.url = request.into();
            let launch = builtin_for_open(&site).unwrap();
            assert_eq!(launch.id, "pixabay");
            assert_eq!(launch.url, expected);
        }
    }
}
