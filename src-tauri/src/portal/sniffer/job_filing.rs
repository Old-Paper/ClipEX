// 职责：规范化文件名并用现有归档/索引事务发布嗅探素材。
// 输入：点击时固定的目标、经验证的私有暂存内容及取消令牌。
// 输出：新素材的落盘和刷新通知，或已归档素材 ID。
use std::path::Path;

use tauri::{AppHandle, Manager};
use url::Url;

use super::{no_target, source_url, stale, transport};
use crate::{
    cancel::CancelToken,
    folders::paths::{name, relative, PinnedDir},
    models::{IpcError, PortalDestination},
    portal::{filing::sniffed, runtime, Portal},
    state::AppState,
};

pub(super) fn validate_target(s: &AppState, target: &PortalDestination) -> Result<(), IpcError> {
    crate::identity::validate_uuid(&target.root_id).map_err(|_| no_target())?;
    if target.rel_dir.len() > 4096 {
        return Err(no_target());
    }
    let root = s.db.get_root(&target.root_id)?.ok_or_else(no_target)?;
    let mut pinned = PinnedDir::root(&root, &s.data_dir).map_err(|_| no_target())?;
    pinned
        .descend(relative(&target.rel_dir).map_err(|_| no_target())?)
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

pub(super) fn referer(page: &Url) -> String {
    format!("{}/", page.origin().ascii_serialization())
}

pub(super) enum Outcome {
    Saved(String),
    Duplicate(String),
}

pub(super) async fn run(
    app: AppHandle,
    target: PortalDestination,
    page: Url,
    item: super::message::Observation,
    policy: transport::Policy,
    cancel: CancelToken,
) -> Result<Outcome, IpcError> {
    let deduplicate = matches!(
        policy.scope,
        transport::Scope::MyInstants | transport::Scope::Pinterest
    );
    let offline = app.state::<Portal>().config.phase4_fixture.clone();
    let verify = target.clone();
    let stage_dir = runtime::worker(app.clone(), move |app| {
        let state = app.state::<AppState>();
        validate_target(&state, &verify)?;
        if let Some(fixture) = &app.state::<Portal>().config.phase4_fixture {
            let root = state.db.get_root(&verify.root_id)?.ok_or_else(no_target)?;
            let mut pinned = PinnedDir::root(&root, &state.data_dir).map_err(|_| no_target())?;
            pinned.descend(&verify.rel_dir).map_err(|_| no_target())?;
            if !fixture.allows_target(&pinned.path) {
                return Err(no_target());
            }
        }
        let base = app.state::<Portal>().stage.lock().unwrap().quarantine()?;
        Ok(tempfile::Builder::new()
            .prefix("sniffer-")
            .tempdir_in(base)?)
    })
    .await?;
    let path = stage_dir.path().join("media.part");
    let media_engine = app.state::<AppState>().media_engine.clone();
    let downloaded = transport::download(
        &item.candidates,
        &referer(&page),
        &path,
        &media_engine,
        &cancel,
        policy,
        offline.as_deref(),
    )
    .await?;
    runtime::worker(app, move |app| {
        let _stage_dir = stage_dir;
        let root = target.root_id.clone();
        let outcome = file(
            &app.state::<AppState>(),
            &path,
            &item.name,
            &page,
            target,
            downloaded,
            deduplicate,
            &cancel,
        )?;
        Ok(match outcome {
            sniffed::FileOutcome::Saved((asset, notice, path)) => {
                runtime::filed(app, root, asset.clone(), notice, path);
                Outcome::Saved(asset)
            }
            sniffed::FileOutcome::Duplicate(asset) => Outcome::Duplicate(asset),
        })
    })
    .await
}

fn file(
    state: &AppState,
    path: &Path,
    name: &str,
    page: &Url,
    target: PortalDestination,
    downloaded: transport::Downloaded,
    deduplicate: bool,
    cancel: &CancelToken,
) -> Result<sniffed::FileOutcome, IpcError> {
    if cancel.is_cancelled() {
        return Err(stale());
    }
    validate_target(state, &target)?;
    sniffed::file(
        state,
        sniffed::SniffedFile {
            path: path.into(),
            stem: stem(name),
            extension: downloaded.extension,
            media_type: downloaded.media_type,
            source_url: source_url(page),
        },
        target,
        deduplicate,
        cancel,
    )
}

#[cfg(test)]
#[path = "browser_direct_pipeline.rs"]
mod browser_direct_pipeline;
