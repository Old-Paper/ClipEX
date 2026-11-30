// 职责：发送受限的 AI JSON 请求，封装可安全显示的错误与重试提示。
// 输入：提供者类别、当前代理设置、预验证的请求 URL、敏感头与有界 JSON。
// 输出：最多 256 KiB 的成功响应，或固定诊断（不保留远端文本）。
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{Client, ClientBuilder, StatusCode};
use serde_json::Value;
use time::format_description::well_known::Rfc2822;
use time::OffsetDateTime;
use url::Url;

use super::ProxyConfigReader;
use crate::{
    models::AiProviderKind,
    network_proxy::{self, ProxyError, ResolvedProxy},
};

const MAX_RESPONSE: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
    pub(crate) retry_after: Option<Duration>,
}

impl Failure {
    pub(crate) const fn new(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            retry_after: None,
        }
    }
}

pub(super) fn client(
    kind: AiProviderKind,
    network_proxy_config: &ProxyConfigReader,
) -> Result<Client, Failure> {
    client_with_proxy(&resolve_proxy(kind, network_proxy_config)?)
}

pub(super) fn resolve_proxy(
    kind: AiProviderKind,
    network_proxy_config: &ProxyConfigReader,
) -> Result<ResolvedProxy, Failure> {
    if kind == AiProviderKind::Local {
        // Local and isolated smoke remain direct even if proxy settings are unusable.
        Ok(ResolvedProxy::direct())
    } else {
        network_proxy::resolve(&network_proxy_config()).map_err(proxy_failure)
    }
}

pub(super) fn client_with_proxy(proxy: &ResolvedProxy) -> Result<Client, Failure> {
    builder_with_proxy(proxy)?.build().map_err(|_| network())
}

#[cfg(test)]
fn client_builder(
    kind: AiProviderKind,
    network_proxy_config: &ProxyConfigReader,
) -> Result<ClientBuilder, Failure> {
    builder_with_proxy(&resolve_proxy(kind, network_proxy_config)?)
}

fn builder_with_proxy(proxy: &ResolvedProxy) -> Result<ClientBuilder, Failure> {
    let local = [
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
    ];
    let builder = Client::builder()
        // Never forward credentials on a redirect or retry at the transport layer.
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .resolve_to_addrs("localhost", &local)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30));
    proxy.apply_client(builder).map_err(proxy_failure)
}

pub(super) async fn post(
    client: &Client,
    url: &Url,
    headers: HeaderMap,
    body: Value,
    dispatch: impl FnOnce() -> Result<(), Failure>,
) -> Result<Vec<u8>, Failure> {
    let request = client.post(url.clone()).headers(headers).json(&body).build()
        .map_err(network_failure)?;
    dispatch()?;
    let mut response = client.execute(request).await.map_err(network_failure)?;
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| retry_delay(value.to_str().ok()?, OffsetDateTime::now_utc()));
        let mut error = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Failure::new("ai_http_auth", "AI 服务未授权；请检查端点和密钥。")
            }
            StatusCode::TOO_MANY_REQUESTS => Failure::new(
                "ai_rate_limited",
                "AI 服务返回 HTTP 429（频率或每日配额受限）。请稍后再试，并检查服务配额；批量识别可先设为 4.2 秒或增大间隔。",
            ),
            StatusCode::SERVICE_UNAVAILABLE => Failure::new(
                "ai_rate_limited",
                "AI 服务暂时不可用，请稍后再试。",
            ),
            _ => network(),
        };
        error.retry_after = retry_after;
        return Err(error);
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_RESPONSE as u64)
    {
        return Err(response_size());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_failure)? {
        if chunk.len() > MAX_RESPONSE - bytes.len() {
            return Err(response_size());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn proxy_failure(error: ProxyError) -> Failure {
    let message = match error {
        ProxyError::AutomaticProxy => "不支持自动代理脚本；请选择手动代理或直连。",
        _ => "无法使用网络代理；请检查网络代理设置。",
    };
    Failure::new("ai_proxy_config", message)
}

fn network_failure(error: reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::new("ai_http_timeout", "AI 请求超时。")
    } else {
        network()
    }
}

fn network() -> Failure {
    Failure::new("ai_http_failed", "无法完成 AI 请求；请检查服务配置与连接。")
}

fn response_size() -> Failure {
    Failure::new("ai_response_too_large", "AI 响应超过 256 KiB 限制。")
}

fn retry_delay(value: &str, now: OffsetDateTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds.min(86_400)));
    }
    let until = OffsetDateTime::parse(value, &Rfc2822).ok()?;
    let seconds = (until - now).whole_seconds().clamp(0, 86_400) as u64;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{NetworkProxyConfig, ProxyMode};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    #[tokio::test]
    async fn rejected_proxy_connect_never_retries_direct() {
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin.local_addr().unwrap();
        // Exercise the real HTTPS proxy route with a non-bypass hostname, while
        // DNS is explicitly pinned to loopback even if a regression goes direct.
        let host = "ai-proxy-test.invalid";
        let target = Url::parse(&format!("https://{host}:{}/v1", origin_addr.port())).unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
        let config = move || NetworkProxyConfig {
            mode: ProxyMode::Manual,
            manual_url: Some(proxy_url.clone()),
            ..Default::default()
        };
        let client = client_builder(AiProviderKind::OpenAi, &config)
            .unwrap()
            .resolve(host, origin_addr)
            .build()
            .unwrap();
        let reject = async {
            let (mut socket, _) = proxy.accept().await.unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                assert!(header.len() < 4096);
                header.push(socket.read_u8().await.unwrap());
            }
            assert!(String::from_utf8(header).unwrap().starts_with(&format!(
                "CONNECT {host}:{} HTTP/1.1\r\n",
                origin_addr.port()
            )));
            socket
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        };
        let request = async {
            tokio::select! {
                _ = origin.accept() => panic!("request bypassed or fell back from proxy"),
                response = post(&client, &target, HeaderMap::new(), Value::Null, || Ok(())) => response,
            }
        };
        let (_, response) = timeout(Duration::from_secs(3), async {
            tokio::join!(reject, request)
        })
        .await
        .expect("loopback proxy test timed out");
        assert_eq!(response, Err(network()));
    }

    #[test]
    fn invalid_proxy_diagnostic_has_no_raw_url_and_pac_is_explained() {
        let invalid = || NetworkProxyConfig {
            mode: ProxyMode::Manual,
            manual_url: Some("http://proxy-user:sentinel@127.0.0.1:25001".into()),
            ..Default::default()
        };
        for provider in [AiProviderKind::Gemini, AiProviderKind::OpenAi] {
            let error = client_builder(provider, &invalid).err().unwrap();
            assert_eq!(error.code, "ai_proxy_config");
            assert!(!error.message.contains("sentinel"));
        }
        assert!(client_builder(AiProviderKind::Local, &invalid).is_ok());
        let automatic = proxy_failure(ProxyError::AutomaticProxy);
        assert_eq!(automatic.code, "ai_proxy_config");
        assert!(automatic.message.contains("自动代理脚本"));
    }

    #[test]
    fn parses_retry_after_delta_and_http_date() {
        let now = OffsetDateTime::parse("Wed, 21 Oct 2015 07:27:30 GMT", &Rfc2822).unwrap();
        assert_eq!(retry_delay("15", now), Some(Duration::from_secs(15)));
        assert_eq!(
            retry_delay("Wed, 21 Oct 2015 07:28:00 GMT", now),
            Some(Duration::from_secs(30))
        );
        assert_eq!(retry_delay("nonsense", now), None);
    }
}
