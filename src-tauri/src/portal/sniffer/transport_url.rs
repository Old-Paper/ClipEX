// 职责：校验素材传输和重定向地址及可公开路由的 IP。
// 输入：不可信 HTTP(S) 地址或一次 DNS 解析结果。
// 输出：清洗后的 URL 或拒绝；不发出网络请求。
use std::net::IpAddr;

use url::{Host, Url};

use crate::models::IpcError;

use super::error;

const MAX_URL: usize = 16 * 1024;

pub(in super::super) fn parse_url(value: &str) -> Result<Url, IpcError> {
    check_raw_url(value)?;
    check_url(Url::parse(value).map_err(|_| blocked())?)
}

pub(in super::super) fn join_url(base: &Url, value: &str) -> Result<Url, IpcError> {
    check_raw_url(value)?;
    check_url(base.join(value).map_err(|_| blocked())?)
}

fn check_raw_url(value: &str) -> Result<(), IpcError> {
    if value.is_empty()
        || value.len() > MAX_URL
        || value.trim() != value
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return Err(blocked());
    }
    // url::Url discards an empty userinfo field; reject even that form.
    let authority = value.strip_prefix("//").or_else(|| {
        value.split_once(':').and_then(|(scheme, rest)| {
            (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                .then_some(rest.trim_start_matches('/'))
        })
    });
    if authority.is_some_and(|rest| {
        rest.trim_start_matches('/')
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|host| host.contains('@'))
    }) {
        return Err(blocked());
    }
    Ok(())
}

fn check_url(mut url: Url) -> Result<Url, IpcError> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > MAX_URL
        || url.port() == Some(0)
        || match url.host() {
            None => true,
            Some(Host::Ipv4(ip)) => !public_ip(ip.into()),
            Some(Host::Ipv6(ip)) => !public_ip(ip.into()),
            Some(Host::Domain(_)) => false,
        }
    {
        return Err(blocked());
    }
    url.set_fragment(None);
    Ok(url)
}

pub(super) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
                    | (224..=255, _, _)
            )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Global unicast only; exclude special-purpose, documentation, and 6to4.
            (0x2000..=0x3fff).contains(&a)
                && !matches!((a, b), (0x2001, 0..=0x01ff | 0x0db8) | (0x2002 | 0x3fff, _))
        }
    }
}

pub(super) fn blocked() -> IpcError {
    error("sniffer_blocked_url", "只允许无凭据的公网 HTTP(S) 素材地址")
}
