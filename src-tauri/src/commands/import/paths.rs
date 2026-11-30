// 职责：检查导入路径的规范身份、保留名称及重解析点；锁定 Windows 路径链。
// 输入：拖放源、挂载根或目标路径，以及应用私有目录。
// 输出：仅包含普通文件或目录的规范绝对路径与 Windows 防重命名守卫。
use std::{
    ffi::OsStr,
    fs::{self, Metadata},
    path::{Component, Path, PathBuf},
};

use crate::{
    media::paths::{is_reparse_point, path_key, reject_private_overlap},
    models::IpcError,
};

pub(super) fn contains(parent: &str, child: &str) -> bool {
    child
        .strip_prefix(parent)
        .is_some_and(|suffix| suffix.is_empty() || parent.ends_with('/') || suffix.starts_with('/'))
}

pub(super) fn invalid() -> IpcError {
    IpcError::new("import_invalid_path", "路径不是可导入的普通文件或文件夹。")
}

pub(super) fn ordinary(meta: &Metadata) -> Result<(), IpcError> {
    if is_reparse_point(meta) {
        return Err(IpcError::new("reparse_point", "不导入符号链接或联接点。"));
    }
    if !meta.is_dir() && !meta.is_file() {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn validate_name(name: &OsStr) -> Result<(), IpcError> {
    let text = name.to_str().ok_or_else(invalid)?;
    if !matches!(Path::new(name).components().next(), Some(Component::Normal(part)) if part == name)
    {
        return Err(invalid());
    }
    #[cfg(windows)]
    {
        let stem = text
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|ending| {
                matches!(
                    ending,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        if reserved
            || text.ends_with(['.', ' '])
            || text.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c))
        {
            return Err(invalid());
        }
    }
    if text.contains('\0') {
        return Err(invalid());
    }
    Ok(())
}

pub(super) struct CheckedPath {
    pub(super) path: PathBuf,
    pub(super) key: String,
    pub(super) is_dir: bool,
    // Open before canonicalization and retain during the operation. Without FILE_SHARE_DELETE
    // an ordinary concurrent process cannot rename/replace the checked Windows path chain.
    #[cfg(windows)]
    _handles: Vec<fs::File>,
}

impl CheckedPath {
    pub(super) fn open(path: &Path, private: &Path) -> Result<Self, IpcError> {
        let checked = Self::inspect(path)?;
        checked.protect_private(private)?;
        Ok(checked)
    }

    pub(super) fn protect_private(&self, private: &Path) -> Result<(), IpcError> {
        reject_private_overlap(&self.path, private)
    }

    pub(super) fn inspect(path: &Path) -> Result<Self, IpcError> {
        path_key(path)?;
        for component in path.components() {
            if let Component::Normal(name) = component {
                validate_name(name)?;
            }
        }
        let mut chain: Vec<_> = path.ancestors().filter(|p| p.is_absolute()).collect();
        #[cfg(windows)]
        let mut handles = Vec::with_capacity(chain.len());
        let mut is_dir = false;
        while let Some(part) = chain.pop() {
            #[cfg(windows)]
            let metadata = {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::{
                    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ,
                };
                // Open directories or files and inspect reparse points instead of following them.
                let handle = fs::OpenOptions::new()
                    .access_mode(FILE_READ_ATTRIBUTES)
                    .share_mode(FILE_SHARE_READ)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(part)?;
                let metadata = handle.metadata()?;
                handles.push(handle);
                metadata
            };
            #[cfg(not(windows))]
            let metadata = fs::symlink_metadata(part)?;
            ordinary(&metadata)?;
            is_dir = metadata.is_dir();
            if !is_dir && !chain.is_empty() {
                return Err(invalid());
            }
        }
        let path = fs::canonicalize(path)?;
        let key = path_key(&path)?;
        Ok(Self {
            path,
            key,
            is_dir,
            #[cfg(windows)]
            _handles: handles,
        })
    }
}
