// 职责：校验官方发布地址，以 SemVer 精度筛选和排序发布。
// 输入：本机版本、渠道偏好和 GitHub Releases API 的不可信数据。
// 输出：单个最新且可安全展示的发布摘要，不解析附件或执行内容。
use semver::Version;
use serde::Deserialize;
use url::Url;

use super::UpdateRelease;

const RELEASE_PREFIX: &str = "https://github.com/Old-Paper/ClipEX/releases/";
const RELEASE_PATH: &str = "/Old-Paper/ClipEX/releases/";
const MAX_URL_BYTES: usize = 2048;
const MAX_SUMMARY_CHARS: usize = 2048;

#[derive(Deserialize)]
pub(crate) struct GitHubRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
}

pub(crate) fn release_url(raw: &str) -> Option<Url> {
    if raw.len() > MAX_URL_BYTES
        || raw.contains('\\')
        || raw.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    let suffix = raw.strip_prefix(RELEASE_PREFIX)?;
    let lower = suffix.to_ascii_lowercase();
    if ["%2f", "%5c", "%2e"]
        .iter()
        .any(|pattern| lower.contains(pattern))
        || suffix
            .split('/')
            .any(|segment| matches!(segment, "." | ".."))
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.path().starts_with(RELEASE_PATH))
    .then_some(url)
}

pub(crate) fn version(raw: &str) -> Option<Version> {
    Version::parse(raw.strip_prefix('v').unwrap_or(raw)).ok()
}

pub(crate) fn choose(
    releases: Vec<GitHubRelease>,
    current: &Version,
    include_prerelease: bool,
) -> Option<UpdateRelease> {
    releases
        .into_iter()
        .filter_map(|item| {
            if item.draft {
                return None;
            }
            let parsed = version(&item.tag_name)?;
            let prerelease = item.prerelease || !parsed.pre.is_empty();
            if (!include_prerelease && prerelease) || !parsed.cmp_precedence(current).is_gt() {
                return None;
            }
            let url = release_url(&item.html_url)?;
            Some((parsed, url, item.body, prerelease))
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0))
        .map(|(version, url, body, prerelease)| UpdateRelease {
            version: version.to_string(),
            url: url.into(),
            summary: body
                .unwrap_or_default()
                .trim()
                .chars()
                .take(MAX_SUMMARY_CHARS)
                .collect(),
            prerelease,
        })
}
