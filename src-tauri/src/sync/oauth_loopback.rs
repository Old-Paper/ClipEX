// 职责：接收一次有效的 Google OAuth loopback 回调，关闭监听后才交换凭据。
// 输入：IPv4 localhost 临时端口、固定回调路径以及一次性 state。
// 输出：授权码或固定取消／错误响应，不回显请求内容。
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::form_urlencoded;
use zeroize::Zeroizing;

use super::OAuthError;
use crate::sync::vault::opaque_token_valid;

const CALLBACK_PATH: &str = "/oauth/callback";
const MAX_HEADERS: usize = 16 * 1024;
const PEER_TIMEOUT: Duration = Duration::from_secs(2);
const OK_PAGE: &str = "<!doctype html><meta charset=utf-8><title>ClipEX</title><p>Return to ClipEX to finish connecting.</p>";
const ERROR_PAGE: &str = "<!doctype html><meta charset=utf-8><title>ClipEX</title><p>This authorization response could not be accepted. Return to ClipEX.</p>";

pub(super) struct Listener {
    tcp: TcpListener,
    port: u16,
}

impl Listener {
    pub(super) async fn bind() -> Result<Self, OAuthError> {
        let tcp = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| OAuthError::Listener)?;
        let port = tcp.local_addr().map_err(|_| OAuthError::Listener)?.port();
        Ok(Self { tcp, port })
    }

    pub(super) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.port)
    }

    pub(super) async fn receive_code(
        self,
        expected: &str,
    ) -> Result<Zeroizing<String>, OAuthError> {
        let authority = format!("127.0.0.1:{}", self.port);
        loop {
            let (mut stream, peer) = self.tcp.accept().await.map_err(|_| OAuthError::Listener)?;
            if !peer.ip().is_loopback() {
                continue;
            }
            let result = tokio::time::timeout(
                PEER_TIMEOUT,
                read_callback(&mut stream, &authority, expected),
            )
            .await
            .ok()
            .flatten();
            let (status, body) = match &result {
                Some(Ok(_)) => ("200 OK", OK_PAGE),
                Some(Err(_)) | None => ("400 Bad Request", ERROR_PAGE),
            };
            let _ = tokio::time::timeout(PEER_TIMEOUT, respond(&mut stream, status, body)).await;
            if let Some(result) = result {
                return result;
            }
        }
    }
}

async fn read_callback(
    stream: &mut TcpStream,
    authority: &str,
    expected: &str,
) -> Option<Result<Zeroizing<String>, OAuthError>> {
    let mut data = Zeroizing::new(Vec::new());
    let mut buf = Zeroizing::new([0_u8; 1024]);
    loop {
        let n = stream.read(&mut *buf).await.ok()?;
        if n == 0 || data.len() + n > MAX_HEADERS {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            return parse_callback(std::str::from_utf8(&data[..end]).ok()?, authority, expected);
        }
    }
}

fn parse_callback(
    headers: &str,
    authority: &str,
    expected: &str,
) -> Option<Result<Zeroizing<String>, OAuthError>> {
    let mut lines = headers.split("\r\n");
    let mut request = lines.next()?.split(' ');
    if request.next()? != "GET" {
        return None;
    }
    let target = request.next()?;
    if !matches!(request.next()?, "HTTP/1.1" | "HTTP/1.0") || request.next().is_some() {
        return None;
    }
    let mut host = None;
    for header in lines {
        let (name, value) = header.split_once(':')?;
        if name.eq_ignore_ascii_case("host")
            && host.replace(value.trim_matches([' ', '\t'])).is_some()
        {
            return None;
        }
    }
    let (path, query) = target.split_once('?')?;
    if host? != authority || path != CALLBACK_PATH || query.contains('#') {
        return None;
    }
    if query.bytes().any(|b| !b.is_ascii_graphic()) {
        return None;
    }
    let mut state = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        let target = match key.as_ref() {
            "state" => &mut state,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if target.replace(Zeroizing::new(value.into_owned())).is_some() {
            return None;
        }
    }
    let state = state?;
    if state.as_str() != expected {
        return None;
    }
    match (code, error) {
        (Some(code), None) if opaque_token_valid(&code) => Some(Ok(code)),
        (None, Some(error)) if !error.is_empty() => Some(Err(OAuthError::Denied)),
        _ => None,
    }
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}
