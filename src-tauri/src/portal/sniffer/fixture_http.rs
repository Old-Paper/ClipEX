// 职责：让自动点验的专属快存通过单次、不可配置的本机 HTTP 请求取样。
// 输入：已签发的精确快存路径、内存样本、有限 gate 与任务取消/时限。
// 输出：reqwest 实际收到的状态、类型及字节；结束时不保留监听器或服务任务。
use std::net::Ipv4Addr;
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, Response};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time;
use uuid::Uuid;

use super::{blocked, request_error, timeout, Net};
use crate::models::IpcError;
use crate::portal::phase4_fixture::Phase4Fixture;

const TOTAL: Duration = Duration::from_secs(19); // includes the fixture's 15s release gate
const CONNECT: Duration = Duration::from_secs(2);

pub(super) async fn get(
    net: &Net<'_>,
    fixture: &Phase4Fixture,
    raw: &str,
    path: &'static str,
) -> Result<Response, IpcError> {
    let (mime, bytes) = fixture.media(raw).ok_or_else(blocked)?;
    let exchange = async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| blocked())?;
        let addr = listener.local_addr().map_err(|_| blocked())?;
        let host = addr.to_string();
        let key = format!("Bearer {}", Uuid::new_v4());
        let client = Client::builder()
            .http1_only()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TOTAL)
            .connect_timeout(CONNECT)
            .build()
            .map_err(request_error)?;
        let receive = async {
            let mut response = client
                .get(format!("http://{host}{path}"))
                .header(reqwest::header::AUTHORIZATION, &key)
                .send()
                .await
                .map_err(request_error)?;
            let status = response.status();
            let kind = response
                .headers()
                .get(CONTENT_TYPE)
                .cloned()
                .ok_or_else(blocked)?;
            let expected = match status.as_u16() {
                200 => bytes.len(),
                503 => 0,
                _ => return Err(blocked()),
            };
            if kind.as_bytes() != mime.as_bytes()
                || response.content_length() != Some(expected as u64)
            {
                return Err(blocked());
            }
            // Drain concurrently with the server writer (the sample can exceed a socket buffer).
            let mut body = Vec::with_capacity(expected);
            while let Some(chunk) = response.chunk().await.map_err(request_error)? {
                if chunk.len() > expected - body.len() {
                    return Err(blocked());
                }
                body.extend_from_slice(&chunk);
            }
            if body.len() != expected {
                return Err(blocked());
            }
            tauri::http::Response::builder()
                .status(status)
                .header(CONTENT_TYPE, kind)
                .header(reqwest::header::CONTENT_LENGTH, body.len())
                .body(body)
                .map(Response::from)
                .map_err(|_| blocked())
        };
        let serve = async {
            let (mut stream, _) = listener.accept().await.map_err(|_| blocked())?;
            // Keep the port reserved until the client is done; accept exactly one connection.
            let mut buf = [0u8; 1024];
            let request = time::timeout(CONNECT, read_head(&mut stream, &mut buf))
                .await
                .map_err(|_| timeout())??;
            if !authorized(request, path, &host, &key) {
                return Err(blocked());
            }
            // No side effect or release marker until the real authenticated GET has arrived.
            let status = fixture.wait_download(raw).await.map_err(|_| blocked())?;
            let (reason, body) = match status {
                200 => ("200 OK", bytes),
                503 => ("503 Service Unavailable", &[][..]),
                _ => return Err(blocked()),
            };
            let head = format!("HTTP/1.1 {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream
                .write_all(head.as_bytes())
                .await
                .map_err(|_| blocked())?;
            stream.write_all(body).await.map_err(|_| blocked())?;
            Ok(())
        };
        // Both futures are owned by this operation, including while waiting at the release gate.
        tokio::try_join!(receive, serve).map(|(response, ())| response)
    };
    net.wait(time::timeout(TOTAL, exchange))
        .await?
        .map_err(|_| timeout())?
}

async fn read_head<'a>(stream: &mut TcpStream, buf: &'a mut [u8]) -> Result<&'a str, IpcError> {
    let mut used = 0;
    while used < buf.len() {
        let size = stream.read(&mut buf[used..]).await.map_err(|_| blocked())?;
        if size == 0 {
            return Err(blocked());
        }
        used += size;
        if buf[..used].windows(4).any(|tail| tail == b"\r\n\r\n") {
            return std::str::from_utf8(&buf[..used]).map_err(|_| blocked());
        }
    }
    Err(blocked())
}

fn authorized(request: &str, path: &str, host: &str, key: &str) -> bool {
    let Some(head) = request.strip_suffix("\r\n\r\n") else {
        return false;
    };
    let mut lines = head.split("\r\n");
    if lines.next() != Some(format!("GET {path} HTTP/1.1").as_str()) {
        return false;
    }
    let (mut got_host, mut got_key) = (false, false);
    for line in lines {
        let Some((name, value)) = line.split_once(": ") else {
            return false;
        };
        if name.eq_ignore_ascii_case("host") && !got_host && value == host {
            got_host = true;
        } else if name.eq_ignore_ascii_case("authorization") && !got_key && value == key {
            got_key = true;
        } else if !(name.eq_ignore_ascii_case("accept") && value == "*/*") {
            return false;
        }
    }
    got_host && got_key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_exact_get_with_its_ephemeral_authority_is_accepted() {
        let path = "/phase4-chime.mp3";
        let host = "127.0.0.1:1234";
        let key = "Bearer fixture-test";
        let valid = format!(
            "GET {path} HTTP/1.1\r\nhost: {host}\r\nauthorization: {key}\r\naccept: */*\r\n\r\n"
        );
        assert!(authorized(&valid, path, host, key));
        for request in [
            valid.replace("GET", "POST"),
            valid.replace(path, &format!("{path}?q=1")),
            valid.replace(host, "localhost:1234"),
            valid.replace(key, "Bearer wrong"),
            valid.replace("accept:", &format!("host: {host}\r\naccept:")),
            valid.replace("accept:", "content-length: 1\r\naccept:"),
            format!("{valid}x"),
        ] {
            assert!(!authorized(&request, path, host, key));
        }
    }
}
