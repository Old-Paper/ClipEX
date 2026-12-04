// 职责：以不覆盖方式将私有暂存媒体送入已挂载库的普通目录。
// 输入：浏览器暂存文件、已验证的挂载目标、文件名与避让令牌。
// 输出：保留目录与文件保护的待提交位置，失败时清理本次产物。
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

#[path = "filing_duplicate.rs"]
mod duplicate;
#[path = "filing_publish.rs"]
mod storage;
use storage::{PublishedFile, WritableTemp};

use super::memory::DirectoryMemory;
use crate::{
    cancel::CancelToken,
    folders::{
        inbox::ensure_at_root,
        paths::{name, PinnedDir},
    },
    media::{
        fingerprint::Stamp,
        ignore_rules::{is_ignored_name, is_ignored_path},
        paths::{is_reparse_point, path_key},
    },
    models::{IpcError, PortalContentKind, PortalDestination},
    state::AppState,
};

const MAX_COLLISIONS: u16 = 1000;

pub(super) fn io_error(_: io::Error) -> IpcError {
    IpcError::new(
        "portal_file_io",
        "无法读写素材网归档文件，请检查目录和可用空间。",
    )
}

pub(super) fn open_staged(path: &Path) -> Result<File, IpcError> {
    let invalid = || io_error(io::ErrorKind::InvalidData.into());
    let regular = |meta: &fs::Metadata| meta.is_file() && !is_reparse_point(meta);
    if !regular(&path.symlink_metadata().map_err(io_error)?) {
        return Err(invalid());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path).map_err(io_error)?;
    if !regular(&file.metadata().map_err(io_error)?) {
        return Err(invalid());
    }
    Ok(file)
}

pub(super) struct Publication {
    // Drop rollback while verified directory handles are still held.
    file: PublishedFile,
    _dir: PinnedDir,
    pub rel_path: String,
    pub leaf: String,
    pub path_key: String,
    pub stamp: Stamp,
    pub file_created: Option<i64>,
    pub fingerprint: String,
}

impl Publication {
    pub fn commit(mut self) -> std::path::PathBuf {
        self.file.keep();
        self._dir.path.join(&self.leaf)
    }
}

pub(super) enum PublishOutcome {
    Published(Publication),
    Duplicate(String),
}

pub(super) fn publish(
    s: &AppState,
    source: &Path,
    destination: &PortalDestination,
    stem: &str,
    extension: &str,
    default_kind: Option<PortalContentKind>,
    duplicate_source: Option<&str>,
    cancel: &CancelToken,
) -> Result<PublishOutcome, IpcError> {
    let invalid = || IpcError::new("portal_invalid_target", "请选择已挂载库内的有效归档目录。");
    name(stem).map_err(|_| IpcError::new("portal_bad_name", "归档文件名无效。"))?;
    let root = s.db.get_root(&destination.root_id)?.ok_or_else(invalid)?;
    let mut dir = PinnedDir::root(&root, &s.data_dir).map_err(|_| invalid())?;
    let root_path = dir.path.clone();
    ready(cancel)?;
    if let Some(kind) = default_kind {
        let saved = DirectoryMemory::load(&s.data_dir).ok();
        let remembered = saved
            .as_ref()
            .and_then(|m| m.valid(&root.root_id, kind, &dir));
        let mut candidate = dir.clone();
        if remembered.is_some_and(|rel| candidate.descend(rel).is_ok()) {
            dir = candidate;
        } else {
            ensure_at_root(&mut dir).map_err(|_| invalid())?;
        }
    } else {
        dir.descend(&destination.rel_dir).map_err(|_| invalid())?;
    }
    if is_ignored_path(&dir.path, true) {
        return Err(invalid());
    }
    // Reject excluded names before creating the temporary publication, including on collision.
    collision_name(stem, extension, 0)?;
    let mut input = open_staged(source)?;
    let size = input.metadata().map_err(io_error)?.len();
    if size == 0 {
        return Err(IpcError::new("portal_empty_download", "下载文件为空。"));
    }
    if let Some(source_url) = duplicate_source {
        let scope = duplicate::Scope {
            root_id: &root.root_id,
            dir: &dir.path,
            source_url,
        };
        if let Some(id) = duplicate::find(s, scope, source, &mut input, cancel)? {
            return Ok(PublishOutcome::Duplicate(id));
        }
    }
    let mut temp = WritableTemp::new(&dir.path).map_err(io_error)?;
    copy(&mut input, temp.writable(), size, cancel)?;
    temp.writable().sync_all().map_err(io_error)?;
    let fingerprint = temp.fingerprint().map_err(io_error)?;
    let stamp = temp.stamp().map_err(io_error)?;
    let file_created =
        crate::media::fingerprint::created_at(&temp.writable().metadata().map_err(io_error)?);
    for attempt in 0..MAX_COLLISIONS {
        ready(cancel)?;
        let leaf = collision_name(stem, extension, attempt)?;
        let path = dir.path.join(&leaf);
        let key = path_key(&path)?;
        // A previous indexed item may survive after its on-disk name has disappeared.
        let indexed = s.db.read(|conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM locations WHERE root_id=?1 AND path_key=?2 AND missing=0)",
                [&root.root_id, &key],
                |row| row.get::<_, bool>(0),
            )?)
        })?;
        if indexed || path.symlink_metadata().is_ok() {
            continue;
        }
        let rel_path = path
            .strip_prefix(&root_path)
            .map_err(|_| invalid())?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        match temp.publish(&path) {
            Ok(file) => {
                return Ok(PublishOutcome::Published(Publication {
                    file,
                    _dir: dir,
                    rel_path,
                    leaf,
                    path_key: key,
                    stamp,
                    file_created,
                    fingerprint,
                }));
            }
            Err((err, returned)) if already_exists(&err) => temp = returned,
            Err((err, _)) => return Err(io_error(err)),
        }
    }
    Err(IpcError::new(
        "portal_name_collision",
        "同名归档过多，请更换文件名。",
    ))
}

fn already_exists(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::AlreadyExists || matches!(err.raw_os_error(), Some(80 | 183))
}

fn collision_name(stem: &str, extension: &str, attempt: u16) -> Result<String, IpcError> {
    let suffix = if attempt == 0 {
        extension.to_owned()
    } else {
        format!(" ({attempt}){extension}")
    };
    let max = 255usize.saturating_sub(suffix.encode_utf16().count());
    let mut units = 0;
    let prefix = if attempt == 0 {
        stem.to_owned()
    } else {
        stem.chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= max
            })
            .collect()
    };
    let leaf = format!("{prefix}{suffix}");
    let invalid = || IpcError::new("portal_bad_name", "归档文件名无效。");
    name(&leaf).map_err(|_| invalid())?;
    if is_ignored_name(&leaf, false) {
        return Err(invalid());
    }
    Ok(leaf)
}

fn copy(
    input: &mut File,
    output: &mut File,
    size: u64,
    cancel: &CancelToken,
) -> Result<(), IpcError> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut read = 0u64;
    loop {
        ready(cancel)?;
        let n = input.read(&mut buffer).map_err(io_error)?;
        if n == 0 {
            break;
        }
        read = read.saturating_add(n as u64);
        if read > size {
            return Err(io_error(io::ErrorKind::InvalidData.into()));
        }
        output.write_all(&buffer[..n]).map_err(io_error)?;
    }
    if read != size {
        return Err(io_error(io::ErrorKind::UnexpectedEof.into()));
    }
    Ok(())
}

pub(super) fn ready(cancel: &CancelToken) -> Result<(), IpcError> {
    if cancel.is_cancelled() {
        return Err(IpcError::new("portal_window_closed", "素材网窗口已关闭。"));
    }
    Ok(())
}
