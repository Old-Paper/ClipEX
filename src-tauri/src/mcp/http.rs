// 职责：解析有界 HTTP/1.x 请求并核对本机目标与来源。
// 输入：回环连接、固定接收截止时间和已绑定端口。
// 输出：严格请求头、最多 256 KiB 的正文或固定 HTTP 错误码。
use std::{
    io::{self, BufRead, BufReader, Read},
    net::TcpStream,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use zeroize::Zeroizing;

const MAX_HEADERS: usize = 8 * 1024;
const MAX_BODY: usize = 256 * 1024;
const MAX_CHUNKS: usize = 4096;
pub(super) type HttpError = u16;

pub(super) type Input<'a> = BufReader<Deadline<'a>>;

pub(super) struct Deadline<'a> {
    socket: &'a TcpStream,
    stop: &'a AtomicBool,
    until: Instant,
}

pub(super) fn reader<'a>(socket: &'a TcpStream, stop: &'a AtomicBool) -> Input<'a> {
    BufReader::with_capacity(
        4096,
        Deadline {
            socket,
            stop,
            until: Instant::now() + Duration::from_secs(3),
        },
    )
}

impl Read for Deadline<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Acquire) || Instant::now() >= self.until {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match self.socket.read(out) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
}

struct Headers {
    raw: Zeroizing<Vec<u8>>,
}

pub(super) struct Request {
    head: Headers,
}

impl Request {
    pub(super) fn read(input: &mut Input<'_>) -> Result<Self, HttpError> {
        let mut raw = Zeroizing::new(Vec::new());
        loop {
            append_line(input, &mut raw, MAX_HEADERS)
                .map_err(|e| if e == 413 { 431 } else { e })?;
            if raw.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let text = std::str::from_utf8(&raw).map_err(|_| 400u16)?;
        let mut lines = text.trim_end_matches("\r\n").split("\r\n");
        let mut request = lines.next().ok_or(400u16)?.split(' ');
        let (Some(method), Some(path), Some(version), None) = (
            request.next(),
            request.next(),
            request.next(),
            request.next(),
        ) else {
            return Err(400);
        };
        if !matches!(version, "HTTP/1.0" | "HTTP/1.1")
            || !field_name(method)
            || !path.starts_with('/')
        {
            return Err(400);
        }
        for line in lines {
            let (key, value) = line.split_once(':').ok_or(400u16)?;
            if !field_name(key)
                || !value
                    .bytes()
                    .all(|b| b == b'\t' || (0x20..=0x7e).contains(&b))
            {
                return Err(400);
            }
        }
        Ok(Self {
            head: Headers { raw },
        })
    }

    fn text(&self) -> &str {
        std::str::from_utf8(&self.head.raw).expect("validated HTTP header")
    }
    pub(super) fn method_path(&self) -> (&str, &str) {
        let (a, _) = self
            .text()
            .split_once("\r\n")
            .expect("validated request line");
        let mut parts = a.split(' ');
        (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        )
    }

    pub(super) fn unique(&self, key: &str) -> Result<Option<&str>, HttpError> {
        let mut values = self
            .text()
            .split("\r\n")
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.trim());
        let first = values.next();
        if values.next().is_some() {
            return Err(400);
        }
        Ok(first)
    }

    pub(super) fn local(&self, port: u16) -> bool {
        self.unique("host")
            .ok()
            .flatten()
            .is_some_and(|value| authority(value, Some(port)))
            && match self.unique("origin") {
                Ok(None) => true,
                Ok(Some(value)) => value
                    .strip_prefix("http://")
                    .or_else(|| value.strip_prefix("https://"))
                    .is_some_and(|host| authority(host, None)),
                Err(_) => false,
            }
    }

    pub(super) fn body(&self, input: &mut Input<'_>) -> Result<Zeroizing<Vec<u8>>, HttpError> {
        if self.unique("expect")?.is_some() {
            return Err(417);
        }
        let length = self.unique("content-length")?;
        match self.unique("transfer-encoding")? {
            Some(encoding) if length.is_none() && encoding.eq_ignore_ascii_case("chunked") => {
                chunked(input)
            }
            Some(_) => Err(400),
            None => {
                let length = length.ok_or(411u16)?;
                if length.is_empty() || !length.bytes().all(|x| x.is_ascii_digit()) {
                    return Err(400);
                }
                let size = length.parse::<usize>().map_err(|_| 413u16)?;
                if size > MAX_BODY {
                    return Err(413);
                }
                let mut bytes = Zeroizing::new(vec![0; size]);
                input.read_exact(&mut bytes).map_err(read_error)?;
                Ok(bytes)
            }
        }
    }
}

fn authority(value: &str, expected: Option<u16>) -> bool {
    let (host, port) = if let Some((host, port)) = value.split_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(port) = port.parse::<u16>() else {
            return false;
        };
        if port == 0 || expected.is_some_and(|p| p != port) {
            return false;
        }
        (host, Some(port))
    } else {
        (value, None)
    };
    let _ = port;
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

fn chunked(input: &mut Input<'_>) -> Result<Zeroizing<Vec<u8>>, HttpError> {
    let mut output = Zeroizing::new(Vec::new());
    let mut line = Zeroizing::new(Vec::new());
    for _ in 0..MAX_CHUNKS {
        line.clear();
        append_line(input, &mut line, 32)?;
        let size = std::str::from_utf8(&line[..line.len() - 2]).map_err(|_| 400u16)?;
        if size.is_empty() || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(400);
        }
        let size = usize::from_str_radix(size, 16).map_err(|_| 413u16)?;
        let total = output
            .len()
            .checked_add(size)
            .filter(|n| *n <= MAX_BODY)
            .ok_or(413u16)?;
        let start = output.len();
        output.resize(total, 0);
        input.read_exact(&mut output[start..]).map_err(read_error)?;
        let mut crlf = [0; 2];
        input.read_exact(&mut crlf).map_err(read_error)?;
        if &crlf != b"\r\n" {
            return Err(400);
        }
        if size == 0 {
            return Ok(output);
        }
    }
    Err(413)
}

fn append_line(input: &mut impl BufRead, out: &mut Vec<u8>, limit: usize) -> Result<(), HttpError> {
    let previous = out.len();
    let available = limit
        .checked_sub(previous)
        .filter(|n| *n > 0)
        .ok_or(413u16)?;
    input
        .take(available as u64)
        .read_until(b'\n', out)
        .map_err(read_error)?;
    if !out[previous..].ends_with(b"\r\n") {
        return Err(if out.len() >= limit { 413 } else { 400 });
    }
    Ok(())
}

fn field_name(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn read_error(err: io::Error) -> HttpError {
    if err.kind() == io::ErrorKind::TimedOut {
        408
    } else {
        400
    }
}
