// 职责：只向固定的 ClipEX GitHub Releases API 发出受限请求。
// 输入：应用的有效网络代理配置；不接受来自 UI 的 URL、令牌或请求头。
// 输出：成功 HTTP + JSON 的发布列表，其他情况归为固定失败。
use std::time::Duration;

use reqwest::{header::ACCEPT, redirect::Policy, Client};

use crate::{models::NetworkProxyConfig, network_proxy};

use super::releases::GitHubRelease;

const ENDPOINT: &str = "https://api.github.com/repos/Old-Paper/ClipEX/releases?per_page=10";
const USER_AGENT: &str = concat!("ClipEX/", env!("CARGO_PKG_VERSION"));
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

pub(crate) async fn fetch(config: NetworkProxyConfig) -> Result<Vec<GitHubRelease>, ()> {
    let proxy = network_proxy::resolve(&config).map_err(|_| ())?;
    let client = proxy
        .apply_client(
            Client::builder()
                .https_only(true)
                .referer(false)
                .redirect(Policy::none())
                .timeout(TIMEOUT)
                .user_agent(USER_AGENT),
        )
        .map_err(|_| ())?
        .build()
        .map_err(|_| ())?;
    let mut response = client
        .get(ENDPOINT)
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if body.len().saturating_add(chunk.len()) > MAX_BODY_BYTES {
            return Err(());
        }
        body.extend_from_slice(&chunk);
    }
    parse_response(&body)
}

pub(super) fn parse_response(body: &[u8]) -> Result<Vec<GitHubRelease>, ()> {
    serde_json::from_slice(body).map_err(|_| ())
}
