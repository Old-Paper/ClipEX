// 职责：限制素材嗅探 HTTP 传输范围、请求时限、重定向和响应体大小。
// 输入：候选或 HLS 资源 URL、原始页面 Referer 和取消令牌。
// 输出：仅连接经验证 IP 的无状态响应及有界读写辅助方法。
use std::future::Future;
#[cfg(test)]
use std::net::SocketAddr;
use std::time::Duration;

use reqwest::header::{HeaderValue, CONTENT_ENCODING, CONTENT_TYPE, LOCATION, REFERER};
use reqwest::{Client, Response, StatusCode};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::time::{self, Instant};
use url::{Host, Url};

use crate::cancel::CancelToken;
use crate::models::IpcError;

#[path = "transport_url.rs"]
mod url_policy;
use url_policy::{blocked, public_ip};
pub(super) use url_policy::{join_url, parse_url};
const MAX_REDIRECTS: usize = 5;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub(super) struct Net<'a> {
    pub(super) cancel: &'a CancelToken,
    deadline: Instant,
    referer: Option<Url>,
    #[cfg(test)]
    pub(super) fixture: Option<SocketAddr>,
}

impl<'a> Net<'a> {
    pub(super) fn new(referer: &str, cancel: &'a CancelToken, timeout: Duration) -> Self {
        // Keep the same-origin page path, never the fragment or sensitive query values.
        let referer = parse_url(referer).ok().map(|mut url| {
            url.set_query(None);
            url
        });
        Self {
            cancel,
            deadline: Instant::now() + timeout,
            referer,
            #[cfg(test)]
            fixture: None,
        }
    }

    pub(super) fn remaining(&self) -> Result<Duration, IpcError> {
        if self.cancel.is_cancelled() {
            return Err(error("sniffer_cancelled", "素材操作已取消"));
        }
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(timeout)
    }

    pub(super) async fn wait<F: Future>(&self, future: F) -> Result<F::Output, IpcError> {
        self.remaining()?;
        tokio::pin!(future);
        let mut poll = time::interval(Duration::from_millis(100));
        loop {
            tokio::select! {
                biased;
                _ = time::sleep_until(self.deadline) => return Err(timeout()),
                _ = poll.tick() => { self.remaining()?; }
                result = &mut future => return Ok(result),
            }
        }
    }

    pub(super) async fn get(&self, mut url: Url) -> Result<Response, IpcError> {
        for hop in 0..=MAX_REDIRECTS {
            let client = self.client(&url).await?;
            let mut request = client.get(url.clone());
            if let Some(referer) = self.referer_for(&url) {
                request = request.header(REFERER, referer);
            }
            let response = self.wait(request.send()).await?.map_err(request_error)?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            if hop == MAX_REDIRECTS {
                break;
            }
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| error("sniffer_redirect", "素材重定向缺少有效目标"))?;
            url = join_url(&url, location)?;
        }
        Err(error("sniffer_redirect", "素材重定向次数过多"))
    }

    fn referer_for(&self, target: &Url) -> Option<HeaderValue> {
        let page = self.referer.as_ref()?;
        if page.scheme() == "https" && target.scheme() != "https" {
            return None;
        }
        let value = if page.origin() == target.origin() {
            page.as_str().to_owned()
        } else {
            format!("{}/", page.origin().ascii_serialization())
        };
        HeaderValue::from_str(&value).ok()
    }

    async fn client(&self, url: &Url) -> Result<Client, IpcError> {
        let port = url.port_or_known_default().ok_or_else(blocked)?;
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(6))
            .timeout(self.remaining()?.min(REQUEST_TIMEOUT))
            .user_agent(USER_AGENT);
        match url.host().ok_or_else(blocked)? {
            Host::Domain(domain) => {
                #[cfg(test)]
                if let Some(addr) = self.fixture.filter(|_| domain == "fixture.test") {
                    return builder
                        .resolve_to_addrs(domain, &[addr])
                        .build()
                        .map_err(request_error);
                }
                if domain.eq_ignore_ascii_case("localhost") || domain.ends_with(".localhost") {
                    return Err(blocked());
                }
                let mut addresses = Vec::new();
                for addr in self
                    .wait(time::timeout(
                        Duration::from_secs(6),
                        tokio::net::lookup_host((domain, port)),
                    ))
                    .await?
                    .map_err(|_| timeout())?
                    .map_err(|_| error("sniffer_network", "无法解析素材服务器"))?
                {
                    if !public_ip(addr.ip()) || addresses.len() >= 64 {
                        return Err(blocked());
                    }
                    addresses.push(addr);
                }
                if addresses.is_empty() {
                    return Err(error("sniffer_network", "素材服务器没有可用地址"));
                }
                // Pin the answers directly in a new client for this hop. The URL retains
                // the original hostname so Host/SNI/certificate checks remain correct.
                builder = builder.resolve_to_addrs(domain, &addresses);
            }
            Host::Ipv4(ip) if !public_ip(ip.into()) => return Err(blocked()),
            Host::Ipv6(ip) if !public_ip(ip.into()) => return Err(blocked()),
            _ => {}
        }
        builder.build().map_err(request_error)
    }
}

pub(super) fn media_body(response: &Response) -> Result<(), IpcError> {
    if response.status() != StatusCode::OK {
        return Err(error(
            "sniffer_unavailable",
            format!("素材服务器返回 HTTP {}", response.status().as_u16()),
        ));
    }
    if response
        .headers()
        .get_all(CONTENT_ENCODING)
        .iter()
        .any(|value| {
            !value
                .to_str()
                .is_ok_and(|s| s.eq_ignore_ascii_case("identity"))
        })
    {
        return Err(error("sniffer_not_media", "不支持压缩编码的素材响应"));
    }
    Ok(())
}

pub(super) fn content_type(response: &Response) -> Option<String> {
    let mut values = response.headers().get_all(CONTENT_TYPE).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        return None;
    }
    Some(value.split(';').next()?.trim().to_ascii_lowercase())
}

pub(super) async fn copy_body<W: AsyncWrite + Unpin>(
    mut response: Response,
    output: &mut W,
    cap: u64,
    net: &Net<'_>,
) -> Result<u64, IpcError> {
    if response.content_length().is_some_and(|len| len > cap) {
        return Err(too_large());
    }
    let mut count = 0;
    while let Some(bytes) = net.wait(response.chunk()).await?.map_err(request_error)? {
        count += bytes.len() as u64;
        if count > cap {
            return Err(too_large());
        }
        net.wait(output.write_all(&bytes)).await?.map_err(disk)?;
    }
    if count == 0 {
        return Err(error("sniffer_not_media", "素材响应为空"));
    }
    net.wait(output.flush()).await?.map_err(disk)?;
    Ok(count)
}

pub(super) fn error(code: &'static str, message: impl Into<String>) -> IpcError {
    IpcError::new(code, message)
}

pub(super) fn too_large() -> IpcError {
    error("sniffer_too_large", "素材超出允许的大小")
}

pub(super) fn disk(_: std::io::Error) -> IpcError {
    error("sniffer_disk", "无法写入素材暂存")
}

fn request_error(err: reqwest::Error) -> IpcError {
    if err.is_timeout() {
        timeout()
    } else {
        error("sniffer_network", "无法读取素材响应")
    }
}

fn timeout() -> IpcError {
    error("sniffer_timeout", "素材请求超时")
}
