// 职责：管理仅回环的 HTTP 线程，先鉴权，再交给 MCP 协议层处理。
// 输入：固定的本机监听地址、当前密钥与写授权、有限 HTTP 请求。
// 输出：单次 JSON/无正文的 HTTP 响应，无 CORS 放行、无后台进程。
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use super::{http, protocol, token::Token, Engine};
use crate::models::IpcError;

struct Access {
    token: Arc<Token>,
    writes: bool,
}

pub(super) struct Server {
    port: u16,
    access: Arc<RwLock<Access>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub(super) fn start(
        port: u16,
        token: Arc<Token>,
        writes: bool,
        engine: Arc<Engine>,
    ) -> Result<Self, IpcError> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| unavailable())?;
        let port = socket.local_addr().map_err(|_| unavailable())?.port();
        socket.set_nonblocking(true).map_err(|_| unavailable())?;
        let access = Arc::new(RwLock::new(Access { token, writes }));
        let stop = Arc::new(AtomicBool::new(false));
        let (listener_stop, listener_access) = (stop.clone(), access.clone());
        let thread = thread::Builder::new()
            .name("clipex-mcp".into())
            .spawn(move || {
                while !listener_stop.load(Ordering::Acquire) {
                    match socket.accept() {
                        Ok((stream, address)) if address.ip().is_loopback() => {
                            serve(stream, port, &listener_stop, &listener_access, &engine)
                        }
                        Ok(_) => (),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::park_timeout(Duration::from_millis(20))
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })
            .map_err(|_| unavailable())?;
        Ok(Self {
            port,
            access,
            stop,
            thread: Some(thread),
        })
    }

    pub(super) fn port(&self) -> u16 {
        self.port
    }

    pub(super) fn reconfigure(&self, token: Arc<Token>, writes: bool) {
        *self.access.write().unwrap() = Access { token, writes };
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn serve(
    mut stream: TcpStream,
    port: u16,
    stop: &AtomicBool,
    access: &RwLock<Access>,
    engine: &Engine,
) {
    if stream.set_nonblocking(false).is_err()
        || stream
            .set_read_timeout(Some(Duration::from_millis(150)))
            .is_err()
        || stream
            .set_write_timeout(Some(Duration::from_millis(750)))
            .is_err()
    {
        return;
    }
    let mut input = http::reader(&stream, stop);
    let response = dispatch(&mut input, port, stop, access, engine);
    drop(input);
    match response {
        Ok(Some(body)) => send(&mut stream, 200, &body),
        Ok(None) => send(&mut stream, 202, &[]),
        Err(status) => {
            send(&mut stream, status, &[]);
            // Windows can reset a connection with unread input, losing the HTTP error.
            // Half-close and discard only already-queued bytes, never parse an unauthorized body.
            let _ = stream.shutdown(Shutdown::Write);
            if stream.set_nonblocking(true).is_ok() {
                let mut discard = [0; 8192];
                for _ in 0..32 {
                    if !matches!(stream.read(&mut discard), Ok(n) if n > 0) {
                        break;
                    }
                }
            }
        }
    }
}

fn dispatch(
    input: &mut http::Input<'_>,
    port: u16,
    stop: &AtomicBool,
    access: &RwLock<Access>,
    engine: &Engine,
) -> Result<Option<Vec<u8>>, u16> {
    let req = http::Request::read(input)?;
    let (method, path) = req.method_path();
    if path != "/mcp" {
        return Err(404);
    }
    let auth = req.unique("authorization").ok().flatten();
    if !req.local(port) || !auth.is_some_and(|v| access.read().unwrap().token.matches(v)) {
        return Err(401);
    }
    if method != "POST" {
        return Err(405);
    }
    if !req.unique("content-type")?.is_some_and(|v| {
        v.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/json")
    }) {
        return Err(415);
    }
    if req
        .unique("mcp-protocol-version")?
        .is_some_and(|v| !protocol::supports(v))
    {
        return Err(400);
    }
    let body = req.body(input)?;
    let access = access.read().unwrap();
    if stop.load(Ordering::Acquire) || !auth.is_some_and(|v| access.token.matches(v)) {
        return Err(401);
    }
    Ok(protocol::handle(engine, &body, access.writes))
}

fn send(socket: &mut TcpStream, status: u16, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        417 => "Expectation Failed",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let extra = match status {
        200 => "Content-Type: application/json\r\n",
        401 => "WWW-Authenticate: Bearer\r\n",
        405 => "Allow: POST\r\n",
        _ => "",
    };
    let result = write!(socket, "HTTP/1.1 {status} {reason}\r\n{extra}Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\n\r\n", body.len());
    if result.is_ok() {
        let _ = socket.write_all(body);
    }
}

fn unavailable() -> IpcError {
    IpcError::new(
        "mcp_listen_failed",
        "无法监听该本机端口，请换一个端口后重试。",
    )
}
