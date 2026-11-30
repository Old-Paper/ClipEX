// 职责：统一解析 ClipEX 的手动、Windows 静态系统与直连代理。
// 输入：应用代理设置或当前 Windows 用户的静态代理配置。
// 输出：素材网、Rust HTTP 客户端与 Rclone 共用的显式路由。
use thiserror::Error;
use url::Url;

use crate::models::{AppSettings, IpcError, NetworkProxyConfig, ProxyMode};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProxyError {
    #[error("invalid or unsupported proxy URL")]
    InvalidUrl,
    #[error("Windows static proxy setting is unavailable or invalid")]
    SystemSettings,
    #[error("automatic proxy scripts are not supported; choose a manual proxy or direct mode")]
    AutomaticProxy,
}

#[derive(Clone, Default)]
pub struct ResolvedProxy {
    http: Option<String>,
    https: Option<String>,
}

pub fn effective(settings: &AppSettings) -> NetworkProxyConfig {
    settings.network_proxy.clone().unwrap_or_else(|| {
        let sync = &settings.sync;
        NetworkProxyConfig {
            mode: sync.proxy_mode,
            manual_url: sync.manual_proxy_url.clone().or_else(|| {
                sync.manual_proxy_port
                    .map(|port| format!("http://127.0.0.1:{port}"))
            }),
            ..Default::default()
        }
    })
}

pub fn resolve(config: &NetworkProxyConfig) -> Result<ResolvedProxy, ProxyError> {
    match config.mode {
        ProxyMode::Direct => Ok(ResolvedProxy::direct()),
        ProxyMode::System => ResolvedProxy::system(),
        ProxyMode::Manual => {
            ResolvedProxy::manual(config.manual_url.as_deref().ok_or(ProxyError::InvalidUrl)?)
        }
    }
}

pub(crate) fn normalize_update(config: &mut NetworkProxyConfig) -> Result<(), IpcError> {
    config.manual_url = if config.mode != ProxyMode::Manual {
        None
    } else {
        Some(
            config
                .manual_url
                .as_deref()
                .and_then(|s| canonical_manual(s).ok())
                .ok_or_else(|| {
                    IpcError::new(
                        "invalid_proxy",
                        "代理地址无效；请只填写协议、主机和端口，不要填写凭据。",
                    )
                })?,
        )
    };
    Ok(())
}

impl ResolvedProxy {
    pub fn direct() -> Self {
        Self::default()
    }

    pub fn manual(raw: &str) -> Result<Self, ProxyError> {
        let url = canonical_manual(raw)?;
        Ok(Self {
            http: Some(url.clone()),
            https: Some(url),
        })
    }

    pub fn system() -> Result<Self, ProxyError> {
        windows_proxy()
    }

    pub fn http(&self) -> Option<&str> {
        self.http.as_deref()
    }

    pub fn https(&self) -> Option<&str> {
        self.https.as_deref()
    }

    pub fn child_proxies(&self) -> (Option<&str>, Option<&str>) {
        (self.http(), self.https())
    }

    pub fn apply_client(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::ClientBuilder, ProxyError> {
        // Even direct mode must disable reqwest's automatic environment discovery.
        let mut builder = builder.no_proxy();
        let bypass = || reqwest::NoProxy::from_string("localhost,127.0.0.0/8,::1");
        if let Some(raw) = self.http() {
            builder = builder.proxy(
                reqwest::Proxy::http(raw)
                    .map_err(|_| ProxyError::InvalidUrl)?
                    .no_proxy(bypass()),
            );
        }
        if let Some(raw) = self.https() {
            builder = builder.proxy(
                reqwest::Proxy::https(raw)
                    .map_err(|_| ProxyError::InvalidUrl)?
                    .no_proxy(bypass()),
            );
        }
        Ok(builder)
    }
}

pub fn canonical_manual(raw: &str) -> Result<String, ProxyError> {
    if raw.len() > 2048 || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ProxyError::InvalidUrl);
    }
    let (scheme, tail) = raw.split_once("://").ok_or(ProxyError::InvalidUrl)?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "socks5" | "socks5h") {
        return Err(ProxyError::InvalidUrl);
    }
    // Inspect the raw authority before URL normalization can discard empty credentials,
    // treat a backslash as slash, or percent-decode an alternative spelling of a host.
    let authority = tail.strip_suffix('/').unwrap_or(tail);
    if authority.is_empty()
        || authority.ends_with(':')
        || authority.contains(['/', '\\', '?', '#', '@', '%', ';', ',', '=', '"', '\''])
    {
        return Err(ProxyError::InvalidUrl);
    }
    // `url` treats socks schemes as non-special, so normalize hosts via HTTP semantics.
    let url = Url::parse(&format!("http://{authority}")).map_err(|_| ProxyError::InvalidUrl)?;
    let host = url.host_str().ok_or(ProxyError::InvalidUrl)?;
    let explicit_port = if authority.starts_with('[') {
        authority
            .split_once(']')
            .and_then(|(_, after)| after.strip_prefix(':'))
    } else {
        authority.split_once(':').map(|(_, port)| port)
    };
    if let Some(port) = explicit_port {
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ProxyError::InvalidUrl);
        }
        let port = port.parse::<u16>().map_err(|_| ProxyError::InvalidUrl)?;
        if port == 0 {
            return Err(ProxyError::InvalidUrl);
        }
        return Ok(format!("{scheme}://{host}:{port}"));
    }
    if matches!(scheme.as_str(), "socks5" | "socks5h") {
        return Ok(format!("{scheme}://{host}:1080"));
    }
    Ok(format!("{scheme}://{host}"))
}

#[cfg(any(windows, test))]
fn parse_system(raw: &str) -> Result<ResolvedProxy, ProxyError> {
    let raw = raw.trim_matches(' ');
    let system_url = |text: &str, default_scheme: &str| {
        let text = text.trim_matches(' ');
        let url = if text.contains("://") {
            text.to_owned()
        } else {
            format!("{default_scheme}://{text}")
        };
        canonical_manual(&url).map_err(|_| ProxyError::SystemSettings)
    };
    if !raw.contains('=') {
        let url = system_url(raw, "http")?;
        return Ok(ResolvedProxy {
            http: Some(url.clone()),
            https: Some(url),
        });
    }
    let mut resolved = ResolvedProxy::default();
    let mut socks = None;
    for entry in raw
        .split(';')
        .filter(|entry| !entry.trim_matches(' ').is_empty())
    {
        let (name, value) = entry.split_once('=').ok_or(ProxyError::SystemSettings)?;
        let name = name.trim_matches(' ').to_ascii_lowercase();
        let (target, default_scheme) = match name.as_str() {
            "http" => (&mut resolved.http, "http"),
            "https" => (&mut resolved.https, "http"),
            "socks" => (&mut socks, "socks5h"),
            "ftp" => continue,
            _ => return Err(ProxyError::SystemSettings),
        };
        if target.is_some() {
            return Err(ProxyError::SystemSettings);
        }
        *target = Some(system_url(value, default_scheme)?);
    }
    if resolved.http.is_none() && resolved.https.is_none() && socks.is_none() {
        return Err(ProxyError::SystemSettings);
    }
    resolved.http = resolved
        .http
        .or_else(|| socks.clone())
        .or_else(|| resolved.https.clone());
    resolved.https = resolved.https.or(socks).or_else(|| resolved.http.clone());
    Ok(resolved)
}

#[path = "network_proxy_windows.rs"]
mod platform;
use platform::windows_proxy;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_canonicalizes_only_proxy_endpoints() {
        for (raw, expected) in [
            ("HTTP://PROXY.Example:80/", "http://proxy.example:80"),
            ("https://proxy.example:443", "https://proxy.example:443"),
            ("socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080"),
            ("socks5h://[::1]:1080", "socks5h://[::1]:1080"),
        ] {
            let proxy = ResolvedProxy::manual(raw).unwrap();
            assert_eq!(proxy.child_proxies(), (Some(expected), Some(expected)));
        }
        for bad in [
            "http://@proxy",
            "https://user:secret@proxy",
            "http://proxy\n",
            "http://proxy\u{0085}",
            "http://proxy/a",
            "http://proxy#",
            "http://proxy?",
            "http://proxy:",
            "http://proxy:0",
            "http://proxy:65536",
            "http:///proxy",
            r"http://proxy\",
            "http://pro%78y",
            "bare:1080",
            "socks4://proxy:1080",
            "file://proxy",
            "http:// proxy",
        ] {
            assert_eq!(canonical_manual(bad), Err(ProxyError::InvalidUrl));
        }
    }

    #[test]
    fn system_single_and_per_scheme_keep_routing_explicit() {
        assert_eq!(ResolvedProxy::direct().child_proxies(), (None, None));
        let proxy = parse_system("proxy.example:8080").unwrap();
        assert_eq!(
            proxy.child_proxies(),
            (
                Some("http://proxy.example:8080"),
                Some("http://proxy.example:8080")
            )
        );
        let proxy =
            parse_system("http=localhost:80; https=proxy.example:8081;ftp=ignored").unwrap();
        assert_eq!(
            proxy.child_proxies(),
            (
                Some("http://localhost:80"),
                Some("http://proxy.example:8081")
            )
        );
        assert!(parse_system("http=localhost:80;http=other:80").is_err());
        assert!(parse_system("https=user@proxy:8080").is_err());
        assert!(parse_system(" ").is_err());
    }
}
