// 职责：对通过公网校验的目标地址集合执行双栈交错竞速拨号，并分类失败原因。
// 输入：已通过整组公网校验的 SocketAddr 列表或原始候选 IP。
// 输出：首个验证对端一致的公网 TCP 连接，或不含域名/IP 的脱敏失败枚举。
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{net::TcpStream, task::JoinSet, time::timeout};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::portal) enum TunnelFailure {
    None = 0,
    FakeIp = 1,
    NonPublic = 2,
    DnsFailed = 3,
    UpstreamUnreachable = 4,
    UpstreamTimeout = 5,
    Busy = 6,
}

impl TunnelFailure {
    pub(in crate::portal) fn from_raw(raw: u8) -> Self {
        match raw {
            1 => Self::FakeIp,
            2 => Self::NonPublic,
            3 => Self::DnsFailed,
            4 => Self::UpstreamUnreachable,
            5 => Self::UpstreamTimeout,
            6 => Self::Busy,
            _ => Self::None,
        }
    }
}

pub(in crate::portal) fn is_fake_ip(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if matches!(v4.octets(), [198, 18 | 19, _, _]))
}

pub(in crate::portal) fn interleave_families(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let Some(first_v6) = addresses.first().map(SocketAddr::is_ipv6) else {
        return addresses;
    };
    let (mut primary, mut secondary): (Vec<_>, Vec<_>) =
        addresses.into_iter().partition(|a| a.is_ipv6() == first_v6);
    primary.reverse();
    secondary.reverse();
    let mut ordered = Vec::with_capacity(primary.len() + secondary.len());
    while !primary.is_empty() || !secondary.is_empty() {
        if let Some(a) = primary.pop() {
            ordered.push(a);
        }
        if let Some(b) = secondary.pop() {
            ordered.push(b);
        }
    }
    ordered
}

pub(super) async fn dial_happy_eyeballs(
    addresses: Vec<SocketAddr>,
) -> Result<TcpStream, TunnelFailure> {
    let ordered = interleave_families(addresses);
    let mut attempts = JoinSet::new();
    let mut iter = ordered.into_iter();
    let spawn_dial = |set: &mut JoinSet<Result<TcpStream, TunnelFailure>>, addr: SocketAddr| {
        set.spawn(async move {
            match timeout(Duration::from_secs(4), TcpStream::connect(addr)).await {
                Err(_) => Err(TunnelFailure::UpstreamTimeout),
                Ok(Err(_)) => Err(TunnelFailure::UpstreamUnreachable),
                Ok(Ok(stream)) if stream.peer_addr().ok() == Some(addr) => Ok(stream),
                Ok(Ok(_)) => Err(TunnelFailure::NonPublic),
            }
        });
    };
    if let Some(first) = iter.next() {
        spawn_dial(&mut attempts, first);
    }
    let mut next_candidate = iter.next();
    let mut last_failure = TunnelFailure::UpstreamUnreachable;
    while !attempts.is_empty() || next_candidate.is_some() {
        if let Some(candidate) = next_candidate {
            tokio::select! {
                biased;
                Some(joined) = attempts.join_next(), if !attempts.is_empty() => {
                    match joined {
                        Ok(Ok(stream)) => return Ok(stream),
                        Ok(Err(kind)) => last_failure = kind,
                        Err(_) => {}
                    }
                    spawn_dial(&mut attempts, candidate);
                    next_candidate = iter.next();
                }
                _ = tokio::time::sleep(Duration::from_millis(250)) => {
                    spawn_dial(&mut attempts, candidate);
                    next_candidate = iter.next();
                }
            }
        } else if let Some(joined) = attempts.join_next().await {
            match joined {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(kind)) => last_failure = kind,
                Err(_) => {}
            }
        }
    }
    Err(last_failure)
}
