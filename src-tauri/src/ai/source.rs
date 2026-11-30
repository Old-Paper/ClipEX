// 职责：绑定素材位置与文件指纹，保护上传切片的本地来源。
// 输入：当前在线库位置、应用私有目录与素材路径。
// 输出：Windows 固定祖先及文件句柄、实时指纹和受信任缩略图选择。
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::Serialize;

use crate::{
    asset_scope::scope_target,
    db::{ai::AiLocation, AppDb},
    folders::paths::PinnedDir,
    media::paths::{is_reparse_point, resolve_current_file},
    models::IpcError,
};

pub(super) struct Source {
    pub path: PathBuf,
    pub fingerprint: String,
    _directory: PinnedDir,
    _file: fs::File,
}

impl Source {
    pub(super) fn open(location: &AiLocation, data: &Path) -> Result<Self, IpcError> {
        let mut dir = PinnedDir::root(&location.root, data).map_err(|_| offline())?;
        let relative = Path::new(&location.relative);
        let parent = relative
            .parent()
            .and_then(Path::to_str)
            .ok_or_else(offline)?;
        dir.descend(&parent.replace('\\', "/"))
            .map_err(|_| offline())?;
        let leaf = relative.file_name().ok_or_else(offline)?;
        let path = resolve_current_file(&dir.path, Path::new(leaf)).map_err(|_| offline())?;
        let file = open_file(&path).map_err(|_| offline())?;
        let metadata = file.metadata().map_err(|_| offline())?;
        let fingerprint = fingerprint(metadata).ok_or_else(offline)?;
        Ok(Self {
            path,
            fingerprint,
            _directory: dir,
            _file: file,
        })
    }
}

pub(super) fn fingerprint(meta: fs::Metadata) -> Option<String> {
    if !meta.is_file() || is_reparse_point(&meta) {
        return None;
    }
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some(format!("{}:{modified}", meta.len()))
}

pub(super) fn candidates(db: &AppDb, data: &Path, root_id: &str) -> Result<Vec<String>, IpcError> {
    let root = db.get_root(root_id)?.ok_or_else(offline)?;
    let root = scope_target(&root.display_path, &root.path_key, data).map_err(|_| offline())?;
    let mut after = String::new();
    let mut candidates = Vec::new();
    loop {
        let page = db.ai_candidate_page(root_id, &after)?;
        if page.is_empty() {
            return Ok(candidates);
        }
        for row in page {
            // Resolve only from indexed paths; validate and pin every task again before extraction.
            let current = resolve_current_file(&root, Path::new(&row.relative))
                .ok()
                .and_then(|path| fs::symlink_metadata(path).ok())
                .and_then(fingerprint);
            if let Some(current) = current {
                if row.analyzed_fingerprint.as_deref() != Some(current.as_str()) {
                    candidates.push(row.asset_id.clone());
                }
            }
            after = row.asset_id;
        }
    }
}

pub(super) fn offline() -> IpcError {
    IpcError::new("ai_offline", "素材不在当前在线库中，或文件无法访问。")
}

#[cfg(windows)]
fn open_file(path: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(windows))]
fn open_file(path: &Path) -> std::io::Result<fs::File> {
    fs::File::open(path)
}

pub(super) fn safe_result<T: Serialize>(value: &T, key: Option<&str>) -> bool {
    let Some(key) = key else {
        return true;
    };
    // A proxy can echo request credentials inside any result field. Reject both literal
    // and JSON-escaped spellings before the hand-off to SQLite or IPC.
    serde_json::to_string(value).is_ok_and(|json| {
        serde_json::to_string(key)
            .is_ok_and(|encoded| !json.contains(&encoded[1..encoded.len() - 1]))
    })
}
