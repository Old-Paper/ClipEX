// 职责：固定库内目录与原件句柄，判断实际碰撞并仅执行无覆盖重命名。
// 输入：已校验挂载、规范相对路径与前后态的文件身份。
// 输出：受保护的源句柄、目标路径和有限的文件版本指纹。
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    folders::{
        paths::{name, present, PinnedDir},
        rename,
    },
    media::paths::{is_reparse_point, path_key},
    models::IpcError,
};

use super::state::conflict;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(in crate::mcp) struct Identity {
    disk: u64,
    index: u64,
    size: u64,
    modified: u64,
    sample: String,
}

pub(super) fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

pub(super) fn check_rel(rel: &str) -> Result<(), IpcError> {
    if rel.len() > 4096 || rel.split('/').count() > 64 {
        return Err(invalid());
    }
    if !rel.is_empty() {
        for part in rel.split('/') {
            name(part)?;
        }
    }
    Ok(())
}

pub(super) fn invalid() -> IpcError {
    IpcError::new(
        "invalid_folder_path",
        "仅允许挂载根内的普通相对路径和文件名。",
    )
}

#[derive(Clone)]
pub(super) struct Parent {
    _pin: PinnedDir,
    pub path: PathBuf,
    pub rel: String,
    pub missing: bool,
    pub missing_dirs: Vec<String>,
}

pub(super) fn parent(
    mut root: PinnedDir,
    rel: &str,
    allow_missing: bool,
) -> Result<Parent, IpcError> {
    check_rel(rel)?;
    let mut missing = false;
    let mut path = root.path.clone();
    let mut actual = String::new();
    let mut missing_dirs = Vec::new();
    if !rel.is_empty() {
        for leaf in rel.split('/') {
            let next = path.join(leaf);
            if !missing && present(&next)? {
                root.child(leaf, false)?;
                path = root.path.clone();
            } else if !allow_missing {
                return Err(invalid());
            } else {
                missing = true;
                path = next;
            }
            let leaf = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(invalid)?;
            actual = crate::folders::paths::join(&actual, leaf);
            if missing {
                missing_dirs.push(actual.clone());
            }
        }
    }
    Ok(Parent {
        _pin: root,
        path,
        rel: actual,
        missing,
        missing_dirs,
    })
}

pub(in crate::mcp) fn open(path: &Path, for_rename: bool, id: &str) -> Result<(File, Identity), IpcError> {
    let (file, stamp) = (|| -> io::Result<_> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_READ,
            };
            let access = FILE_GENERIC_READ | if for_rename { DELETE } else { 0 };
            options
                .access_mode(access)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        #[cfg(not(windows))]
        {
            let _ = for_rename;
            let meta = fs::symlink_metadata(path)?;
            if is_reparse_point(&meta) || !meta.is_file() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        let mut file = options.open(path)?;
        let meta = file.metadata()?;
        if is_reparse_point(&meta) || !meta.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (disk, index, modified, links) = key(&file, &meta)?;
        if links != 1 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let size = meta.len();
        let mut hash = Sha256::new();
        const SAMPLE: u64 = 65536;
        let mut buffer = vec![0; size.min(SAMPLE) as usize];
        for offset in [
            0,
            size.saturating_sub(SAMPLE) / 2,
            size.saturating_sub(SAMPLE),
        ] {
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut buffer)?;
            hash.update(&buffer);
        }
        Ok((
            file,
            Identity {
                disk,
                index,
                size,
                modified,
                sample: format!("{:x}", hash.finalize()),
            },
        ))
    })()
    .map_err(|_| conflict(id))?;
    Ok((file, stamp))
}

#[cfg(windows)]
fn key(file: &File, meta: &fs::Metadata) -> io::Result<(u64, u64, u64, u64)> {
    use std::{
        mem::MaybeUninit,
        os::windows::{fs::MetadataExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    let mut info = MaybeUninit::uninit();
    // SAFETY: valid live file and writable out parameter.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let i = unsafe { info.assume_init() };
    Ok((
        u64::from(i.dwVolumeSerialNumber),
        (u64::from(i.nFileIndexHigh) << 32) | u64::from(i.nFileIndexLow),
        meta.last_write_time(),
        u64::from(i.nNumberOfLinks),
    ))
}

#[cfg(unix)]
fn key(_: &File, meta: &fs::Metadata) -> io::Result<(u64, u64, u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((
        meta.dev(),
        meta.ino(),
        meta.mtime() as u64 * 1_000_000_000 + meta.mtime_nsec() as u64,
        meta.nlink(),
    ))
}

pub(super) struct Movement {
    pub id: String,
    pub file: File,
    pub from: PathBuf,
    pub to: PathBuf,
    pub(super) from_pin: Option<Parent>,
    pub(crate) _to_pin: Parent,
    pub(super) sidecar_paths: Option<(String, String)>,
}

impl Movement {
    pub(super) fn run(&self, reverse: bool) -> Result<(), IpcError> {
        let (from, to) = if reverse {
            (&self.to, &self.from)
        } else {
            (&self.from, &self.to)
        };
        if present(to).map_err(|_| conflict(&self.id))? || path_key(from)? == path_key(to)? {
            return Err(conflict(&self.id));
        }
        #[cfg(windows)]
        let result = rename::rename_handle(&self.file, to);
        #[cfg(not(windows))]
        let result = rename::rename(from, to, false);
        result.map_err(|_| conflict(&self.id))
    }
}
