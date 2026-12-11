// 职责：绑定素材网独立 Profile、按会话动态解析代理及隔离验收入口。
// 输入：应用数据目录、全局代理读取闭包、隔离模式及测试环境变量。
// 输出：原生视图配置；普通启动不会接受测试 URL，新会话可读取最新代理。
use std::{path::PathBuf, sync::Arc};

use url::{Origin, Url};

use crate::models::NetworkProxyConfig;
#[cfg(windows)]
use crate::network_proxy::{resolve, ProxyError, ResolvedProxy};

#[cfg(windows)]
pub(super) type ProxySource = Arc<dyn Fn() -> NetworkProxyConfig + Send + Sync>;

pub(crate) struct PortalConfig {
    pub profile: PathBuf,
    pub isolated: bool,
    pub mock: Option<Url>,
    pub phase4_fixture: Option<Arc<super::phase4_fixture::Phase4Fixture>>,
    #[cfg(windows)]
    pub(super) proxy: ProxySource,
    #[cfg(windows)]
    pub(super) smoke_proxy_port: Option<u16>,
    pub smoke_cdp_port: Option<u16>,
    pub smoke_guard_flag: Option<PathBuf>,
}

impl PortalConfig {
    pub fn new(
        data_dir: PathBuf,
        isolated: bool,
        proxy: impl Fn() -> NetworkProxyConfig + Send + Sync + 'static,
    ) -> std::io::Result<Arc<Self>> {
        #[cfg(not(windows))]
        let _ = proxy;
        let mock = if isolated {
            std::env::var_os("CLIPEX_PORTAL_SMOKE_URL")
                .map(|raw| {
                    raw.to_str()
                        .and_then(super::url_policy::network_url)
                        .filter(|u| {
                            u.scheme() == "http"
                                && u.host_str() == Some("127.0.0.1")
                                && u.port().is_some_and(|p| p != 0)
                                && u.query().is_none()
                                && u.fragment().is_none()
                        })
                        .ok_or_else(|| std::io::Error::other("Invalid portal mock endpoint"))
                })
                .transpose()?
        } else {
            None
        };
        let phase4_fixture = super::phase4_fixture::load(&data_dir, isolated)?;
        let smoke_cdp_port = if mock.is_some() || phase4_fixture.is_some() {
            std::env::var("CLIPEX_PORTAL_SMOKE_CDP")
                .ok()
                .map(|raw| {
                    raw.parse::<u16>()
                        .ok()
                        .filter(|port| *port >= 1024)
                        .ok_or_else(|| std::io::Error::other("Invalid portal mock CDP port"))
                })
                .transpose()?
        } else {
            None
        };
        #[cfg(windows)]
        let smoke_proxy_port = if let (Some(mock_port), Some(cdp_port)) =
            (mock.as_ref().and_then(Url::port), smoke_cdp_port)
        {
            std::env::var_os("CLIPEX_PORTAL_SMOKE_PROXY_PORT")
                .map(|raw| parse_smoke_proxy_port(raw.to_str(), mock_port, cdp_port))
                .transpose()?
        } else {
            None
        };
        Ok(Arc::new(Self {
            profile: data_dir.join("portal_webview"),
            isolated,
            mock,
            phase4_fixture,
            #[cfg(windows)]
            proxy: Arc::new(proxy),
            #[cfg(windows)]
            smoke_proxy_port,
            smoke_cdp_port,
            smoke_guard_flag: smoke_cdp_port.map(|_| data_dir.join("portal-guard-active")),
        }))
    }

    pub fn mock_origin(&self) -> Option<Origin> {
        self.mock.as_ref().map(Url::origin)
    }

    #[cfg(windows)]
    pub(super) fn resolve_proxy(&self) -> Result<ResolvedProxy, ProxyError> {
        resolve_current_proxy(self.isolated, &*self.proxy)
    }
}

#[cfg(windows)]
fn resolve_current_proxy(
    isolated: bool,
    proxy: &dyn Fn() -> NetworkProxyConfig,
) -> Result<ResolvedProxy, ProxyError> {
    if isolated {
        // The isolated browser uses only its test route; never inspect global settings.
        Ok(ResolvedProxy::direct())
    } else {
        resolve(&proxy())
    }
}

#[cfg(windows)]
fn parse_smoke_proxy_port(raw: Option<&str>, mock: u16, cdp: u16) -> std::io::Result<u16> {
    raw.filter(|raw| raw.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|raw| raw.parse::<u16>().ok())
        .filter(|port| *port >= 1024 && *port != mock && *port != cdp)
        .ok_or_else(|| std::io::Error::other("Invalid portal smoke proxy port"))
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    #[test]
    fn isolated_portal_does_not_read_global_proxy_settings() {
        let direct = resolve_current_proxy(true, &|| panic!("resolved real settings")).unwrap();
        assert_eq!((direct.http(), direct.https()), (None, None));
    }

    #[test]
    fn smoke_proxy_port_must_be_distinct_and_unprivileged() {
        assert_eq!(
            parse_smoke_proxy_port(Some("8125"), 8123, 8124).unwrap(),
            8125
        );
        for bad in [
            None,
            Some("8123"),
            Some("8124"),
            Some("80"),
            Some("+8125"),
            Some("65536"),
        ] {
            assert!(parse_smoke_proxy_port(bad, 8123, 8124).is_err());
        }
    }
}
