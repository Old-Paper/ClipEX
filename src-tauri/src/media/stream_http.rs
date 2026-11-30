// 职责：解析受限的回环 HTTP 媒体请求并生成不会泄露源路径的响应。
// 输入：已限定大小/时限的 HTTP 请求、固定 Host 和视频字节范围。
// 输出：严格校验的预览参数及标准 200、206、416 响应头。
use std::io;
use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

#[path = "stream_cors.rs"]
mod cors;

use super::video_contract::PreviewMode;

const HEADER_MAX: usize = 8192;
const HEADER_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Request {
    pub head: bool,
    pub asset: Uuid,
    pub mode: PreviewMode,
    pub start: f64,
    pub epoch: u64,
    pub range: Range,
    pub cors: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Range {
    Full,
    From(u64, Option<u64>),
    Suffix(u64),
    Invalid,
}

impl Range {
    fn parse(header: &str) -> Self {
        let Some((start, stop)) = header
            .strip_prefix("bytes=")
            .and_then(|v| v.split_once('-'))
        else {
            return Self::Invalid;
        };
        match (number(start), number(stop)) {
            (Some(a), Some(b)) if a <= b => Self::From(a, Some(b)),
            (Some(a), None) if stop.is_empty() => Self::From(a, None),
            (None, Some(b)) if start.is_empty() && b > 0 => Self::Suffix(b),
            _ => Self::Invalid,
        }
    }

    pub(super) fn finite(self, len: u64) -> Option<(u64, u64, bool)> {
        let last = len.checked_sub(1)?;
        match self {
            Self::Full => Some((0, last, false)),
            Self::From(start, stop) if start < len => {
                Some((start, stop.unwrap_or(last).min(last), true))
            }
            Self::Suffix(amount) => Some((len.saturating_sub(amount), last, true)),
            _ => None,
        }
    }
}

fn number(s: &str) -> Option<u64> {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

pub(super) async fn bounded_header(socket: &mut TcpStream) -> Result<String, &'static str> {
    tokio::time::timeout(HEADER_TIMEOUT, read_header(socket))
        .await
        .map_err(|_| "408 Request Timeout")?
}

async fn read_header(socket: &mut TcpStream) -> Result<String, &'static str> {
    let mut bytes = [0; HEADER_MAX];
    let mut used: usize = 0;
    loop {
        if used == bytes.len() {
            return Err("431 Request Header Fields Too Large");
        }
        let n = socket
            .read(&mut bytes[used..])
            .await
            .map_err(|_| "400 Bad Request")?;
        if n == 0 {
            return Err("400 Bad Request");
        }
        let previous = used;
        used += n;
        let start = previous.saturating_sub(3);
        if let Some(end) = bytes[start..used].windows(4).position(|w| w == b"\r\n\r\n") {
            if start + end + 4 != used {
                return Err("400 Bad Request"); // No bodies or pipelining.
            }
            return String::from_utf8(bytes[..start + end].into()).map_err(|_| "400 Bad Request");
        }
    }
}

pub(super) fn envelope<'a>(header: &'a str, host: &str) -> Result<(bool, &'a str, Range), &'static str> {
    const BAD: &str = "400 Bad Request";
    let mut lines = header.split("\r\n");
    let mut line = lines.next().ok_or(BAD)?.split(' ');
    let head = match line.next() {
        Some("GET") => false,
        Some("HEAD") => true,
        _ => return Err("405 Method Not Allowed"),
    };
    let target = line.next().ok_or(BAD)?;
    if line.next() != Some("HTTP/1.1") || line.next().is_some() {
        return Err(BAD);
    }
    let mut seen_host = false;
    let mut range = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(BAD)?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !value.bytes().all(|b| b == b'\t' || (32..127).contains(&b))
        {
            return Err(BAD);
        }
        let value = value.trim();
        if name.eq_ignore_ascii_case("host") {
            if seen_host || value != host {
                return Err(BAD);
            }
            seen_host = true;
        } else if name.eq_ignore_ascii_case("range") {
            if range.replace(Range::parse(value)).is_some() {
                return Err(BAD);
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length") && value != "0")
        {
            return Err(BAD);
        }
    }
    if !seen_host {
        return Err(BAD);
    }
    Ok((head, target, range.unwrap_or(Range::Full)))
}

pub(super) fn parse(header: &str, host: &str, secret: &[u8; 32]) -> Result<Request, &'static str> {
    const BAD: &str = "400 Bad Request";
    let (head, target, range) = envelope(header, host)?;
    let query = target.strip_prefix("/media?").ok_or("404 Not Found")?;
    let mut asset = None;
    let mut mode = None;
    let mut start = None;
    let mut epoch = None;
    let mut token = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').ok_or(BAD)?;
        match key {
            "asset_id" if asset.is_none() => asset = Some(value),
            "mode" if mode.is_none() => {
                mode = Some(match value {
                    "hover" => PreviewMode::Hover,
                    "quicklook" => PreviewMode::Quicklook,
                    _ => return Err(BAD),
                })
            }
            "t" if start.is_none() => {
                start = Some(
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .ok_or(BAD)?,
                )
            }
            "epoch" if epoch.is_none() => epoch = Some(number(value).ok_or(BAD)?),
            "token" if token.is_none() => token = Some(value),
            _ => return Err(BAD), // Unknown fields, duplicate keys, and client paths never pass.
        }
    }
    if !token.is_some_and(|encoded| valid_token(encoded, secret)) {
        return Err("403 Forbidden");
    }
    Ok(Request {
        head,
        asset: asset
            .and_then(|value| {
                Uuid::parse_str(value)
                    .ok()
                    .filter(|id| id.to_string() == value)
            })
            .ok_or("404 Not Found")?,
        mode: mode.ok_or(BAD)?,
        start: start.ok_or(BAD)?,
        epoch: epoch.ok_or(BAD)?,
        range,
        cors: cors::response_headers(header),
    })
}

pub(super) fn valid_token(encoded: &str, secret: &[u8; 32]) -> bool {
    if encoded.len() != 43 {
        return false; // Length and Base64 shape are public; only compare the 256 secret bits.
    }
    let mut received = [0; 32];
    URL_SAFE_NO_PAD.decode_slice(encoded, &mut received).ok() == Some(32)
        && bool::from(received.ct_eq(secret))
}

pub(super) async fn response(
    socket: &mut (impl AsyncWrite + Unpin),
    status: &str,
    headers: &str,
) -> io::Result<()> {
    let response = format!("HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n{headers}\r\n");
    write(socket, response.as_bytes()).await
}

pub(super) async fn error(
    socket: &mut (impl AsyncWrite + Unpin),
    status: &'static str,
) -> io::Result<()> {
    response(socket, status, "Content-Length: 0\r\n").await
}

pub(super) async fn write(socket: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, socket.write_all(bytes)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_ranges_clamp_and_reject_multiple_or_reversed() {
        assert_eq!(Range::parse("bytes=6-99").finite(12), Some((6, 11, true)));
        assert_eq!(Range::parse("bytes=-20").finite(12), Some((0, 11, true)));
        assert_eq!(Range::parse("bytes=12-").finite(12), None);
        assert_eq!(Range::parse("bytes=4-3").finite(12), None);
        assert_eq!(Range::parse("bytes=0-1,3-4").finite(12), None);
    }

    #[test]
    fn only_scoped_parameters_and_precise_host_match() {
        let key = [7; 32];
        let token = URL_SAFE_NO_PAD.encode(key);
        let query = format!(
            "asset_id={}&mode=hover&t=0.000&epoch=4&token={token}",
            Uuid::nil()
        );
        let request = format!("GET /media?{query} HTTP/1.1\r\nHost: 127.0.0.1:79");
        assert!(parse(&request, "127.0.0.1:79", &key).is_ok());
        assert_eq!(
            parse(&request, "127.0.0.1:79", &[11; 32]).err(),
            Some("403 Forbidden")
        );
        assert!(parse(&request, "127.0.0.1:80", &key).is_err());
        let path = request.replace(" HTTP", "&path=C:/secrets HTTP");
        assert!(parse(&path, "127.0.0.1:79", &key).is_err());
    }
}
