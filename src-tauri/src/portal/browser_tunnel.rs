// 职责：只为经准入的公网 HTTPS 连接转发字节，不解析或降级 TLS。
// 输入：本机 CONNECT 请求与当次完整 A/AAAA 集合；不接受任意协议或端口。
// 输出：连接到固定 SocketAddr 的 TCP 隧道或关闭；不保留请求数据。
use std::{io, net::SocketAddr, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, TcpStream}, sync::oneshot, task::JoinSet, time::timeout};
use url::{Host, Url};
use super::super::{public_https, public_ip};

fn denied() -> io::Error { io::Error::other("browser destination denied") }
const HEADER: usize = 8192;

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

async fn connect(url: &Url) -> io::Result<TcpStream> {
    let addresses = match url.host().ok_or_else(denied)? {
        Host::Domain(name) => {
            // Absolute name prevents resolver search suffixes from altering the target.
            let fqdn = format!("{}.", name.trim_end_matches('.'));
            let resolved = tokio::net::lookup_host((fqdn.as_str(), 443)).await?;
            checked(resolved)?
        }
        Host::Ipv4(ip) => checked([SocketAddr::new(ip.into(), 443)])?,
        Host::Ipv6(ip) => checked([SocketAddr::new(ip.into(), 443)])?,
    };
    // Dial only the validated addresses. No hostname is passed to a second resolver or upstream.
    for addr in addresses {
        if let Ok(Ok(stream)) = timeout(Duration::from_secs(3), TcpStream::connect(addr)).await {
            if stream.peer_addr()? == addr { return Ok(stream); }
            return Err(denied());
        }
    }
    Err(denied())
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
            // Chromium waits for 200 before sending TLS; reject ambiguous pipelining.
            if pos+4 != header.len() { return Err(denied()); }
            return target(&header);
        }
    }
    Err(denied())
}

async fn session(mut client: TcpStream) -> io::Result<()> {
    let route = timeout(Duration::from_secs(10), async {
        let url = read_target(&mut client).await?;
        connect(&url).await
    }).await;
    let Ok(Ok(mut upstream)) = route else {
        return client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    };
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
    tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

pub(super) async fn serve(listener: TcpListener, mut stopped: oneshot::Receiver<()>, verified: Arc<AtomicBool>) {
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            _ = tasks.join_next(), if !tasks.is_empty() => {},
            client = listener.accept() => {
                let Ok((client, addr)) = client else { break };
                if addr.ip().is_loopback() && verified.load(Ordering::Acquire) && tasks.len() < 64 {
                    tasks.spawn(timeout(Duration::from_secs(1800), session(client)));
                }
            }
        }
    }
    // JoinSet Drop aborts handshakes, lookups, pending connects and active socket relays.
}
