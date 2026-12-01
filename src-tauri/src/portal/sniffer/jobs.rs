// 职责：限制并发并连接媒体下载、原子归档与单文件探测。
// 输入：同一页面的资源选择、当前素材目录和窗口取消令牌。
// 输出：已保存的素材 ID，或不暴露本机路径的诊断。
use std::{path::Path, sync::Arc, time::Duration};

use tauri::{AppHandle, Manager};
use tokio::sync::Semaphore;
use url::Url;

use super::{message::Observation, no_target, source_url, stale, transport};
use crate::{
    cancel::CancelToken,
    folders::paths::{name, relative, PinnedDir},
    models::{IpcError, PortalDestination, SnifferDownloadRequest},
    portal::{filing::sniffed, runtime, Portal},
    state::AppState,
};

fn busy() -> IpcError {
    IpcError::new("sniffer_busy", "下载队列繁忙，请稍后重试。")
}

fn referer(page: &Url) -> String {
    format!("{}/", page.origin().ascii_serialization())
}

fn validate_target(s: &AppState, destination: &PortalDestination) -> Result<(), IpcError> {
    let root = s.db.get_root(&destination.root_id)?.ok_or_else(no_target)?;
    let mut pinned = PinnedDir::root(&root, &s.data_dir).map_err(|_| no_target())?;
    pinned
        .descend(relative(&destination.rel_dir).map_err(|_| no_target())?)
        .map_err(|_| no_target())?;
    if crate::media::ignore_rules::is_ignored_path(&pinned.path, true) {
        return Err(no_target());
    }
    Ok(())
}

pub(super) fn clean_name(raw: &str) -> String {
    let value: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(96)
        .collect();
    let value = value.replace("..", "_");
    let value = value.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if value.is_empty() {
        "media".into()
    } else if name(value).is_err() {
        format!("media_{value}")
    } else {
        value.to_owned()
    }
}

fn stem(raw: &str) -> String {
    let clean = clean_name(raw);
    let input = clean.rsplit_once('.').filter(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "gif"
                | "avif"
                | "bmp"
                | "mp4"
                | "webm"
                | "m3u8"
                | "mp3"
                | "wav"
                | "ogg"
                | "m4a"
                | "flac"
                | "aac"
        )
    });
    clean_name(input.map_or(clean.as_str(), |(base, _)| base))
}

pub(crate) async fn download(
    app: AppHandle,
    request: SnifferDownloadRequest,
) -> Result<String, IpcError> {
    let epoch = request.epoch;
    let key = request.key;
    run(app, &epoch, Some((&key, request.destination)), None).await
}

#[cfg(windows)]
pub(super) async fn quick(
    app: AppHandle,
    epoch: &str,
    item: Observation,
) -> Result<String, IpcError> {
    run(app, epoch, None, Some(item)).await
}

async fn acquire(
    limiter: Arc<Semaphore>,
    cancel: &CancelToken,
) -> Result<tokio::sync::OwnedSemaphorePermit, IpcError> {
    let pending = limiter.acquire_owned();
    tokio::pin!(pending);
    let mut clock = tokio::time::interval(Duration::from_millis(200));
    loop {
        tokio::select! {
            result = &mut pending => return result.map_err(|_| busy()),
            _ = clock.tick() => if cancel.is_cancelled() { return Err(stale()); },
        }
    }
}

async fn run(
    app: AppHandle,
    epoch: &str,
    requested: Option<(&str, PortalDestination)>,
    quick: Option<Observation>,
) -> Result<String, IpcError> {
    let portal = app.state::<Portal>();
    let cancel = portal.window_cancel();
    let (limiter, queue) = {
        let state = portal.sniffer.lock().unwrap();
        (state.jobs.clone(), state.queued.clone())
    };
    let _queue = queue.try_acquire_owned().map_err(|_| busy())?;
    let _slot = acquire(limiter, &cancel).await?;
    let (page, target, candidates, media_type, stem) = {
        let state = portal.sniffer.lock().unwrap();
        if cancel.is_cancelled() || state.epoch != epoch {
            return Err(stale());
        }
        let page = state.page.clone().ok_or_else(stale)?;
        let target = state.target.clone().ok_or_else(no_target)?;
        let item = if let Some((key, requested)) = requested {
            if requested.root_id != target.root_id || requested.rel_dir != target.rel_dir {
                return Err(no_target());
            }
            state.lookup(epoch, key)?
        } else {
            quick.as_ref().ok_or_else(stale)?
        };
        (
            page,
            target,
            item.candidates.clone(),
            item.kind.media_type(),
            stem(&item.name),
        )
    };
    let verify = target.clone();
    let stage_dir = runtime::worker(app.clone(), move |app| {
        validate_target(&app.state::<AppState>(), &verify)?;
        let base = app.state::<Portal>().stage.lock().unwrap().quarantine()?;
        Ok(tempfile::Builder::new()
            .prefix("sniffer-")
            .tempdir_in(base)?)
    })
    .await?;
    let path = stage_dir.path().join("media.part");
    let sidecar = app.state::<AppState>().sidecar_dir.clone();
    let downloaded = transport::download(
        &candidates,
        &referer(&page),
        &path,
        sidecar.as_deref(),
        &cancel,
    )
    .await?;
    if downloaded.media_type != media_type || (quick.is_some() && downloaded.extension != ".mp3") {
        return Err(IpcError::new(
            "sniffer_not_media",
            "服务器返回的文件类型与所选资源不符。",
        ));
    }
    runtime::worker(app, move |app| {
        let _stage_dir = stage_dir;
        file(
            app,
            path.as_path(),
            stem,
            &page,
            target,
            downloaded,
            &cancel,
        )
    })
    .await
}

fn file(
    app: &AppHandle,
    path: &Path,
    stem: String,
    page: &Url,
    target: PortalDestination,
    downloaded: transport::Downloaded,
    cancel: &CancelToken,
) -> Result<String, IpcError> {
    let root = target.root_id.clone();
    let (asset, notice, path) = sniffed::file(
        &app.state::<AppState>(),
        sniffed::SniffedFile {
            path: path.into(),
            stem,
            extension: downloaded.extension,
            media_type: downloaded.media_type,
            source_url: source_url(page),
        },
        target,
        cancel,
    )?;
    runtime::filed(app, root, asset.clone(), notice, path);
    Ok(asset)
}

pub(crate) async fn preview(
    app: AppHandle,
    epoch: String,
    key: String,
) -> Result<String, IpcError> {
    let portal = app.state::<Portal>();
    let cancel = portal.window_cancel();
    let (page, url, limiter) = {
        let state = portal.sniffer.lock().unwrap();
        let item = state.lookup(&epoch, &key)?;
        let url = item.preview.clone().ok_or_else(stale)?;
        (
            state.page.clone().ok_or_else(stale)?,
            url,
            state.previews.clone(),
        )
    };
    let _slot = limiter.try_acquire_owned().map_err(|_| busy())?;
    transport::preview(&url, &referer(&page), &cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_traversal_and_invalid_path_chars() {
        for raw in [
            "../evil.mp3",
            "..\\evil.mp3",
            "bad:*?|<>.png",
            "   ",
            "NUL.mp3",
            "foo..bar.mp4",
        ] {
            let result = stem(raw);
            assert!(name(&result).is_ok(), "{result}");
            assert!(!result.contains(".."));
        }
        assert_eq!(stem("../evil.mp3"), "__evil");
        assert_eq!(stem("海浪.MP3"), "海浪");
    }
}
