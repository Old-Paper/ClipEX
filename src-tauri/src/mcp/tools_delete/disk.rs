// 职责：在已固定的挂载内核验删除路径，并仅删除已验证的普通文件。
// 输入：固定挂载、SQLite 相对路径和规范路径键。
// 输出：实际缺失或磁盘删除结果；拒绝越界、链接和非普通文件。
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use crate::{
    folders::paths::{present, relative, PinnedDir},
    media::paths::{is_reparse_point, path_key},
    models::IpcError,
};

use super::{ident::Ident, FileAction};

pub(super) struct Target {
    _parent: PinnedDir,
    path: PathBuf,
    pub(super) file: Option<File>,
}

pub(super) fn target(
    mut parent: PinnedDir,
    rel: &str,
    key: &str,
    permanent: bool,
    identity: Option<&Ident>,
) -> Result<Target, IpcError> {
    relative(rel)?;
    if rel.is_empty() || path_key(&parent.path.join(rel))? != key {
        return Err(conflict());
    }
    let (dir, leaf) = rel.rsplit_once('/').unwrap_or(("", rel));
    if !dir.is_empty() {
        for part in dir.split('/') {
            if !present(&parent.path.join(part))? {
                let path = parent.path.join(part);
                return Ok(Target {
                    _parent: parent,
                    path,
                    file: None,
                });
            }
            parent.child(part, false)?;
        }
    }
    let path = parent.path.join(leaf);
    let file = match open_file(&path, permanent) {
        Ok(file) => {
            if identity.is_some_and(|expected| !expected.matches(&path, &file)) {
                return Err(replaced());
            }
            if path_key(&fs::canonicalize(&path)?)? != key {
                return Err(conflict());
            }
            Some(file)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    Ok(Target {
        _parent: parent,
        path,
        file,
    })
}

impl Target {
    pub(super) fn apply(self, to_trash: bool) -> Result<FileAction, IpcError> {
        let Some(file) = self.file else {
            if present(&self.path)? {
                return Err(conflict());
            }
            return Ok(FileAction::AlreadyMissing);
        };
        if to_trash {
            recycle(&self.path, &file)?;
            Ok(FileAction::Trashed)
        } else {
            delete(&self.path, file)?;
            Ok(FileAction::Deleted)
        }
    }
}

pub(super) fn open_file(path: &Path, permanent: bool) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let (extra_access, extra_share) = if permanent {
            (DELETE, 0)
        } else {
            (0, FILE_SHARE_DELETE | FILE_SHARE_WRITE)
        };
        options
            .access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA | extra_access)
            .share_mode(FILE_SHARE_READ | extra_share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(not(windows))]
    {
        let _ = permanent;
        check_file(&fs::symlink_metadata(path)?)?;
    }
    let file = options.open(path)?;
    check_file(&file.metadata()?)?;
    Ok(file)
}

fn check_file(meta: &fs::Metadata) -> io::Result<()> {
    if !meta.is_file() || is_reparse_point(meta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file with no reparse point",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn recycle(path: &Path, file: &File) -> Result<(), IpcError> {
    super::recycle::recycle(path, file)
}

#[cfg(not(windows))]
fn recycle(_path: &Path, _file: &File) -> Result<(), IpcError> {
    Err(IpcError::new(
        "unsupported_platform",
        "此平台不支持 Windows 系统回收站。",
    ))
}

#[cfg(windows)]
fn delete(_path: &Path, file: File) -> Result<(), IpcError> {
    use std::{mem::size_of, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FileDispositionInfoEx, SetFileInformationByHandle, FILE_DISPOSITION_FLAG_DELETE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX,
    };

    let disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    };
    // SAFETY: The open file handle selects the original file; the input buffer has the required layout.
    let result = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfoEx,
            (&disposition as *const FILE_DISPOSITION_INFO_EX).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn delete(path: &Path, _file: File) -> Result<(), IpcError> {
    check_file(&fs::symlink_metadata(path)?)?;
    fs::remove_file(path)?;
    Ok(())
}

fn conflict() -> IpcError {
    IpcError::new("mcp_delete_conflict", "素材路径已变更，无法安全删除。")
}

fn replaced() -> IpcError {
    super::replaced()
}
