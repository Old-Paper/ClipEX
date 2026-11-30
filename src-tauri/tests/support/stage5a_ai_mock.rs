// 职责：模拟 OpenAI 兼容连接，记录每次请求并可阻塞指定响应。
// 输入：仅 127.0.0.1 的测试请求与按序预设的响应。
// 输出：有界 HTTP 报文、请求计时和无公网的测试断言。
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(15);

pub struct Request {
    pub path: String,
    pub authorization: Option<String>,
    pub body: Value,
    pub at: Instant,
}

pub enum Reply {
    Probe,
    Suggest,
    #[allow(dead_code)] // Only the STEP 13-B integration test needs this reply.
    Expand(Value),
    RateLimited(u8),
    Invalid,
    Hold(Receiver<()>),
}

pub struct Mock {
    pub url: String,
    incoming: Receiver<Request>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Mock {
    pub fn new(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (send, incoming) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let worker = thread::spawn(move || {
            let mut replies = replies.into_iter();
            while !flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &mut replies, &send, &flag),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("loopback accept failed: {e}"),
                }
            }
        });
        Self {
            url,
            incoming,
            stop,
            worker: Some(worker),
        }
    }

    pub fn request(&self) -> Request {
        self.incoming
            .recv_timeout(TIMEOUT)
            .expect("missing loopback request")
    }

    pub fn expect_quiet(&self, duration: Duration) {
        match self.incoming.recv_timeout(duration) {
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Ok(request) => panic!("unexpected loopback request to {}", request.path),
            Err(e) => panic!("loopback worker stopped: {e}"),
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let worker = self.worker.take().unwrap();
        if !thread::panicking() {
            worker.join().unwrap();
        } else {
            let _ = worker.join();
        }
    }
}

fn suggestions() -> Value {
    json!({
        "asset_category": "参考素材",
        "summary": "用于测试的合成素材。",
        "moods": ["空灵", "静谧"],
        "keywords": ["灯塔", "海岸"],
        "media_traits": "柔光",
    })
}

fn serve(
    mut stream: TcpStream,
    replies: &mut impl Iterator<Item = Reply>,
    send: &Sender<Request>,
    stop: &AtomicBool,
) {
    // Winsock accepts the listener's nonblocking mode on the new socket too.
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    stream.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut first = String::new();
    match reader.read_line(&mut first) {
        Ok(0) => return,
        Ok(_) => {}
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ) =>
        {
            return
        }
        Err(err) => panic!("could not read loopback request line: {err}"),
    }
    let mut parts = first.split_whitespace();
    assert_eq!(parts.next(), Some("POST"));
    let path = parts.next().unwrap().to_owned();
    let mut length = None;
    let mut authorization = None;
    for _ in 0..64 {
        let mut line = String::new();
        assert!((2..=8192).contains(&reader.read_line(&mut line).unwrap()));
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.split_once(':').unwrap();
        if key.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
        if key.eq_ignore_ascii_case("authorization") {
            authorization = Some(value.trim().to_owned());
        }
    }
    let length = length.expect("mock expects a bounded JSON message with Content-Length");
    assert!(
        length <= 1024 * 1024,
        "request exceeded test bound: {length}"
    );
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    send.send(Request {
        path,
        authorization,
        body: serde_json::from_slice(&body).unwrap(),
        at: Instant::now(),
    })
    .unwrap();
    let mut held = false;
    let reply = match replies.next().expect("unexpected extra loopback request") {
        Reply::Hold(release) => {
            held = true;
            while !stop.load(Ordering::Acquire) {
                match release.recv_timeout(Duration::from_millis(20)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Ok(()) => break,
                }
            }
            if stop.load(Ordering::Acquire) {
                return;
            }
            Reply::Suggest
        }
        reply => reply,
    };
    let envelope = |content: String| json!({ "choices": [{ "message": { "content": content } }] });
    let (status, headers, body) = match reply {
        Reply::Probe => ("200 OK", String::new(), envelope("OK".into())),
        Reply::Suggest => ("200 OK", String::new(), envelope(suggestions().to_string())),
        Reply::Expand(value) => ("200 OK", String::new(), envelope(value.to_string())),
        Reply::Invalid => ("200 OK", String::new(), envelope("not a suggestion".into())),
        Reply::RateLimited(seconds) => (
            "429 Too Many Requests",
            format!("Retry-After: {seconds}\r\n"),
            json!({ "error": "sensitive synthetic upstream text" }),
        ),
        Reply::Hold(_) => unreachable!(),
    };
    let body = body.to_string();
    let result = write!(stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len(),
    );
    if let Err(err) = result {
        use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, NotConnected};
        assert!(
            held && matches!(
                err.kind(),
                BrokenPipe | ConnectionAborted | ConnectionReset | NotConnected
            ),
            "could not write loopback response: {err}"
        );
    }
}
