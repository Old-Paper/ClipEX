// 职责：只读交付已索引缩略图及按需协商的静帧高清代理。
// 输入：私有共享缓存、SQLite 在线卡片、经过令牌认证的本地 HTTP 请求。
// 输出：安全限长的 image/webp 响应，不接受原件路径或生成指令。
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    collections::VecDeque,
    fs::File,
    io,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{io::AsyncReadExt, net::TcpStream};
use uuid::Uuid;

use crate::{cancel::CancelToken, db::AppDb};

use super::{
    proxy_cache::ProxyCache,
    still_contract::{canonical_id, StillError, StillPreview, StillTier},
    still_worker,
    stream_http::{self, error, Range},
    video_probe::SourceStamp,
};

pub(crate) struct StillHttp {
    db: Arc<AppDb>,
    cache: Arc<ProxyCache>,
    displays: Mutex<VecDeque<Display>>,
    data_dir: PathBuf,
}

#[derive(Clone)]
struct Display {
    id: Uuid,
    proxy: PathBuf,
    source: PathBuf,
    stamp: SourceStamp,
}

impl StillHttp {
    pub(crate) fn new(db: Arc<AppDb>, cache: Arc<ProxyCache>, data_dir: PathBuf) -> Self {
        Self {
            db,
            cache,
            data_dir,
            displays: Mutex::default(),
        }
    }

    pub(crate) fn authorize(&self, id: Uuid, proxy: PathBuf, source: PathBuf, stamp: SourceStamp) {
        let mut displays = self.displays.lock().unwrap_or_else(|p| p.into_inner());
        displays.retain(|entry| entry.id != id);
        if displays.len() == 8 {
            displays.pop_front();
        }
        displays.push_back(Display {
            id,
            proxy,
            source,
            stamp,
        });
    }

    fn open(&self, id: Uuid, tier: StillTier) -> Option<File> {
        let (ext, thumb) = self.db.still_card(&id.to_string())?;
        if !super::still_contract::is_still(&ext) {
            return None;
        }
        match tier {
            StillTier::Thumb => self.cache.open_still_thumb(thumb.as_deref()?),
            StillTier::Display => {
                let display = self
                    .displays
                    .lock()
                    .ok()?
                    .iter()
                    .find(|entry| entry.id == id)?
                    .clone();
                let info = self
                    .db
                    .resolve_asset_path(&id.to_string(), &self.data_dir)
                    .ok()?;
                if Path::new(&info.abs_path) != display.source
                    || SourceStamp::read(&display.source).ok()? != display.stamp
                {
                    return None;
                }
                self.cache.open_still(&display.proxy, tier.edge())
            }
        }
    }

    pub(super) async fn serve(
        self: &Arc<Self>,
        mut socket: TcpStream,
        header: &str,
        host: &str,
        secret: &[u8; 32],
    ) -> io::Result<()> {
        let (head, asset, tier) = match request(header, host, secret) {
            Ok(request) => request,
            Err(status) => return error(&mut socket, status).await,
        };
        let state = self.clone();
        let Some(file) = tokio::task::spawn_blocking(move || state.open(asset, tier))
            .await
            .ok()
            .flatten()
        else {
            return error(&mut socket, "404 Not Found").await;
        };
        let length = file.metadata()?.len();
        stream_http::response(&mut socket, "200 OK", &format!(
            "Content-Type: image/webp\r\nContent-Length: {length}\r\nCross-Origin-Resource-Policy: cross-origin\r\n"
        )).await?;
        if !head {
            let mut file = tokio::fs::File::from_std(file).take(length);
            let mut buffer = [0; 32 * 1024];
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let size = file.read(&mut buffer).await?;
                    if size == 0 {
                        return Ok::<(), io::Error>(());
                    }
                    stream_http::write(&mut socket, &buffer[..size]).await?;
                }
            })
            .await??;
        }
        Ok(())
    }
}

fn request(
    header: &str,
    host: &str,
    secret: &[u8; 32],
) -> Result<(bool, Uuid, StillTier), &'static str> {
    let (head, target, range) = stream_http::envelope(header, host)?;
    if range != Range::Full {
        return Err("400 Bad Request");
    }
    let (path, query) = target.split_once('?').ok_or("404 Not Found")?;
    let tier = match path {
        "/still-thumb" => StillTier::Thumb,
        "/still-display" => StillTier::Display,
        _ => return Err("404 Not Found"),
    };
    let mut token = None;
    let mut asset = None;
    for part in query.split('&') {
        match part.split_once('=') {
            Some(("token", value)) if token.is_none() => token = Some(value),
            Some(("asset_id", value)) if asset.is_none() => asset = Some(value),
            _ => return Err("400 Bad Request"),
        }
    }
    if !token.is_some_and(|value| stream_http::valid_token(value, secret)) {
        return Err("403 Forbidden");
    }
    let asset = asset.and_then(canonical_id).ok_or("404 Not Found")?;
    Ok((head, asset, tier))
}

pub(super) fn url(
    address: SocketAddrV4,
    secret: &[u8; 32],
    tier: StillTier,
    id: Uuid,
) -> StillPreview {
    let route = match tier {
        StillTier::Thumb => "thumb",
        StillTier::Display => "display",
    };
    let token = URL_SAFE_NO_PAD.encode(secret);
    StillPreview {
        url: format!("http://{address}/still-{route}?asset_id={id}&token={token}"),
    }
}

pub(super) fn scan_thumb(
    source: &Path,
    input: &File,
    asset: &str,
    thumbs: &Path,
    cancel: &CancelToken,
) -> Result<String, StillError> {
    let id = canonical_id(asset).ok_or(StillError::Unavailable)?;
    let root = thumbs.parent().ok_or(StillError::Unavailable)?;
    let cache = ProxyCache::for_scan(root).map_err(|_| StillError::Unavailable)?;
    let stamp = SourceStamp::read(source).map_err(|_| StillError::Unavailable)?;
    let executable = std::env::current_exe().map_err(|_| StillError::Unavailable)?;
    let path = still_worker::prepare_from_file(
        &executable,
        &cache,
        id,
        source,
        input,
        stamp,
        StillTier::Thumb,
        cancel,
    )?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(StillError::Unavailable)?;
    let bucket = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .ok_or(StillError::Unavailable)?;
    Ok(format!("{bucket}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_http_authentication_rejects_invalid_token_id_and_path() {
        let host = "127.0.0.1:7777";
        let key = [19; 32];
        let token = URL_SAFE_NO_PAD.encode(key);
        let id = Uuid::new_v4();
        let req = |id: &str, token: &str| {
            format!("GET /still-thumb?asset_id={id}&token={token} HTTP/1.1\r\nHost: {host}")
        };
        assert_eq!(
            request(&req(&id.to_string(), &token), host, &key),
            Ok((false, id, StillTier::Thumb))
        );
        assert_eq!(
            request(&req(&id.to_string(), "forged"), host, &key),
            Err("403 Forbidden")
        );
        assert_eq!(
            request(&req("../file", &token), host, &key),
            Err("404 Not Found")
        );
        assert_eq!(
            request(
                &req(&id.to_string(), &format!("{token}&path=C:/file")),
                host,
                &key
            ),
            Err("400 Bad Request")
        );
    }
}
