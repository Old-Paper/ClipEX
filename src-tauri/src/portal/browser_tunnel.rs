// 职责：只为经准入的公网 HTTPS 连接转发字节，不解析或降级 TLS。
// 输入：本机 CONNECT 请求与当次完整 A/AAAA 集合；不接受任意协议或端口。
// 输出：竞速连接到固定公网 SocketAddr 的有界空闲回收 TCP 隧道与脱敏失败分类。
#[path = "browser_tunnel_dial.rs"]
mod dial;
#[cfg(test)]
pub(super) use dial::interleave_families;
pub(super) use dial::{is_fake_ip, TunnelFailure};

use std::{
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc,
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{oneshot, watch},
    task::JoinSet,
    time::timeout,
};
use url::{Host, Url};
use super::super::{public_https, public_ip};

fn denied() -> io::Error { io::Error::other("browser destination denied") }
const HEADER: usize = 8192;
const MAX_TUNNELS: usize = 256;
const IDLE_LIMIT_MS: u64 = 90_000;

pub(super) fn target(header: &[u8]) -> io::Result<Url> {
    let text = std::str::from_utf8(header).map_err(|_| denied())?;
    let (start, headers) = text.split_once("\r\n").ok_or_else(denied)?;
    let mut parts = start.split(' ');
    if parts.next() != Some("CONNECT") { return Err(denied()); }
    let authority = parts.next().ok_or_else(denied)?;
    if parts.next() != Some("HTTP/1.1") || parts.next().is_some()
        || !authority.ends_with(":443") || !authority.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)) {
        return Err(denied());
    }
    let mut matched = false;
    for line in headers.split("\r\n").filter(|s| !s.is_empty()) {
        let (name, value) = line.split_once(':').ok_or_else(denied)?;
        if name.eq_ignore_ascii_case("host") {
            if matched || !value.trim().eq_ignore_ascii_case(authority) { return Err(denied()); }
            matched = true;
        }
    }
    if !matched { return Err(denied()); }
    public_https(&format!("https://{authority}/")).ok_or_else(denied)
}

pub(super) fn checked(addresses: impl IntoIterator<Item=SocketAddr>) -> io::Result<Vec<SocketAddr>> {
    let mut result = Vec::new();
    for addr in addresses {
        if !public_ip(addr.ip()) || addr.port() != 443 || result.len() == 64 { return Err(denied()); }
        result.push(addr);
    }
    if result.is_empty() { return Err(denied()); }
    Ok(result)
}

async fn connect(url: &Url) -> Result<TcpStream, TunnelFailure> {
    let addresses = match url.host().ok_or(TunnelFailure::NonPublic)? {
        Host::Domain(name) => {
            let fqdn = format!("{}.", name.trim_end_matches('.'));
            let resolved: Vec<SocketAddr> = tokio::net::lookup_host((fqdn.as_str(), 443))
                .await
                .map_err(|_| TunnelFailure::DnsFailed)?
                .take(65)
                .collect();
            if resolved.is_empty() {
                return Err(TunnelFailure::DnsFailed);
            }
            if resolved.iter().any(|a| is_fake_ip(a.ip())) {
                return Err(TunnelFailure::FakeIp);
            }
            checked(resolved).map_err(|_| TunnelFailure::NonPublic)?
        }
        Host::Ipv4(ip) => {
            let addr = SocketAddr::new(ip.into(), 443);
            if is_fake_ip(addr.ip()) { return Err(TunnelFailure::FakeIp); }
            checked([addr]).map_err(|_| TunnelFailure::NonPublic)?
        }
        Host::Ipv6(ip) => checked([SocketAddr::new(ip.into(), 443)]).map_err(|_| TunnelFailure::NonPublic)?,
    };
    dial::dial_happy_eyeballs(addresses).await
}

async fn read_target(client: &mut TcpStream) -> io::Result<Url> {
    let mut header = Vec::new();
    let mut buf = [0; 1024];
    while header.len() < HEADER {
        let next = (HEADER-header.len()).min(buf.len());
        let n = client.read(&mut buf[..next]).await?;
        if n == 0 { break; }
        header.extend_from_slice(&buf[..n]);
        if let Some(pos) = header.windows(4).position(|s| s == b"\r\n\r\n") {
            if pos+4 != header.len() { return Err(denied()); }
            return target(&header);
        }
    }
    Err(denied())
}

struct Tracked<'a> {
    inner: &'a mut TcpStream,
    epoch: Instant,
    last_ms: &'a AtomicU64,
}

impl Tracked<'_> {
    fn touch(&self) {
        self.last_ms.store(self.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

impl AsyncRead for Tracked<'_> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut *self.inner).poll_read(cx, buf);
        if matches!(&poll, Poll::Ready(Ok(()))) && buf.filled().len() > before { self.touch(); }
        poll
    }
}

impl AsyncWrite for Tracked<'_> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let poll = Pin::new(&mut *self.inner).poll_write(cx, buf);
        if matches!(&poll, Poll::Ready(Ok(n)) if *n > 0) { self.touch(); }
        poll
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.inner).poll_shutdown(cx)
    }
}

async fn session(mut client: TcpStream, note: Arc<AtomicU8>) -> io::Result<()> {
    let route = timeout(Duration::from_secs(10), async {
        let url = read_target(&mut client).await.map_err(|_| TunnelFailure::NonPublic)?;
        connect(&url).await
    }).await;
    let mut upstream = match route {
        Ok(Ok(stream)) => stream,
        Err(_) | Ok(Err(TunnelFailure::UpstreamTimeout)) => {
            note.store(TunnelFailure::UpstreamTimeout as u8, Ordering::Release);
            return client.write_all(b"HTTP/1.1 504 Gateway Timeout\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
        Ok(Err(kind @ (TunnelFailure::DnsFailed | TunnelFailure::UpstreamUnreachable))) => {
            note.store(kind as u8, Ordering::Release);
            return client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
        Ok(Err(kind)) => {
            note.store(kind as u8, Ordering::Release);
            return client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
    };
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
    let epoch = Instant::now();
    let last_ms = AtomicU64::new(0);
    let mut c = Tracked { inner: &mut client, epoch, last_ms: &last_ms };
    let mut u = Tracked { inner: &mut upstream, epoch, last_ms: &last_ms };
    tokio::select! {
        res = tokio::io::copy_bidirectional(&mut c, &mut u) => { let _ = res?; }
        _ = async {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let now = epoch.elapsed().as_millis() as u64;
                if now.saturating_sub(last_ms.load(Ordering::Relaxed)) >= IDLE_LIMIT_MS { break; }
            }
        } => {}
    }
    Ok(())
}

pub(super) async fn serve(
    listener: TcpListener,
    mut stopped: oneshot::Receiver<()>,
    mut reset: watch::Receiver<u64>,
    verified: Arc<AtomicBool>,
    note: Arc<AtomicU8>,
) {
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            changed = reset.changed() => {
                if changed.is_err() { break; }
                tasks.abort_all();
            }
            _ = tasks.join_next(), if !tasks.is_empty() => {},
            client = listener.accept() => {
                let Ok((mut client, addr)) = client else { break };
                if !addr.ip().is_loopback() || !verified.load(Ordering::Acquire) { continue; }
                if tasks.len() >= MAX_TUNNELS {
                    note.store(TunnelFailure::Busy as u8, Ordering::Release);
                    tokio::spawn(async move {
                        let _ = timeout(Duration::from_secs(2),
                            client.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        ).await;
                    });
                } else {
                    tasks.spawn(timeout(Duration::from_secs(1800), session(client, note.clone())));
                }
            }
        }
    }
}
