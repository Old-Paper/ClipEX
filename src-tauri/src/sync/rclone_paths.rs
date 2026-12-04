// 职责：限制 Rclone 对象键、成对目录及本地媒体路径。
// 输入：同步命名空间、持久根标识和经用户选择的目的地。
// 输出：规范的对象键、不可穿透链接的路径，以及媒体正清单。
use std::{
    fs,
    path::{Path, PathBuf},
};

use super::provider::ProviderError;
use crate::{cancel::CancelToken, media::paths};

pub(super) const MEDIA_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "heic", "heif", "avif", "psd",
    "ico", "svg", "mp4", "m4v", "mov", "mkv", "webm", "avi", "mpg", "mpeg", "wmv", "flv", "mts",
    "m2ts", "ts", "3gp", "mxf", "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "aif", "aiff",
    "wma",
];

pub(super) fn check_cancel(cancel: &CancelToken) -> Result<(), ProviderError> {
    if cancel.is_cancelled() {
        Err(ProviderError::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) fn uuid(value: &str) -> Result<&str, ProviderError> {
    let parsed = uuid::Uuid::parse_str(value).map_err(|_| ProviderError::InvalidPath)?;
    if parsed.is_nil() || parsed.hyphenated().to_string() != value {
        return Err(ProviderError::InvalidPath);
    }
    Ok(value)
}

pub(super) fn component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 180
        && !value.starts_with('.')
        && !value.ends_with('.')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub(super) fn remote(key: &str) -> Result<String, ProviderError> {
    if key.len() > 1024 || !key.split('/').all(component) {
        return Err(ProviderError::InvalidPath);
    }
    Ok(format!("clipex:{key}"))
}

pub(super) fn validate_upload(local: &Path, key: &str) -> Result<(), ProviderError> {
    let source = local
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ProviderError::InvalidPath)?;
    let mut parts = key.split('/');
    if parts.next() != Some(super::rclone::mirror_roots::META) {
        return Err(ProviderError::InvalidPath);
    }
    uuid(parts.next().ok_or(ProviderError::InvalidPath)?)?;
    if parts.next() != Some("metadata") {
        return Err(ProviderError::InvalidPath);
    }
    uuid(parts.next().ok_or(ProviderError::InvalidPath)?)?;
    let leaf = parts.next().ok_or(ProviderError::InvalidPath)?;
    if parts.next().is_some() || leaf != source {
        return Err(ProviderError::InvalidPath);
    }
    let (id, ext) = leaf.split_once('.').ok_or(ProviderError::InvalidPath)?;
    uuid(id)?;
    if !matches!(ext, "json" | "commit") {
        return Err(ProviderError::InvalidPath);
    }
    Ok(())
}

pub(super) fn canonical_directory(path: &Path) -> Result<PathBuf, ProviderError> {
    // `current_root` verifies ancestors before canonicalization, including Windows junctions.
    let key = paths::path_key(path).map_err(|_| ProviderError::InvalidPath)?;
    paths::current_root(path.to_str().ok_or(ProviderError::InvalidPath)?, &key)
        .map_err(|_| ProviderError::InvalidPath)
}

pub(super) fn separate_directory(
    path: &Path,
    app_data: &Path,
    mounted_roots: &[PathBuf],
) -> Result<PathBuf, ProviderError> {
    let path = canonical_directory(path)?;
    paths::reject_private_overlap(&path, app_data).map_err(|_| ProviderError::InvalidPath)?;
    let key = paths::path_key(&path).map_err(|_| ProviderError::InvalidPath)?;
    for root in mounted_roots {
        // Also check lexical identity for disconnected mounts: never repurpose one as exchange.
        let root_key = paths::path_key(root).map_err(|_| ProviderError::InvalidPath)?;
        let linked_key = fs::canonicalize(root)
            .ok()
            .and_then(|root| paths::path_key(&root).ok());
        if paths::keys_overlap(&key, &root_key)
            || linked_key.is_some_and(|root| paths::keys_overlap(&key, &root))
        {
            return Err(ProviderError::InvalidPath);
        }
    }
    Ok(path)
}

pub(super) fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| MEDIA_EXTENSIONS.contains(&s.to_ascii_lowercase().as_str()))
}

pub(super) fn safe_name(name: &str) -> Result<&str, ProviderError> {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let device_name = stem.to_ascii_uppercase();
    let reserved = matches!(
        device_name.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        device_name.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if reserved
        || name.is_empty()
        || name.encode_utf16().count() > 175
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name.starts_with(' ')
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err(ProviderError::InvalidPath);
    }
    Ok(name)
}

#[cfg(windows)]
pub(super) fn pin_directory(path: &Path) -> Result<Vec<fs::File>, ProviderError> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    };
    let ancestors: Vec<_> = path.ancestors().filter(|path| path.is_absolute()).collect();
    let mut handles = Vec::with_capacity(ancestors.len());
    for ancestor in ancestors.into_iter().rev() {
        let handle = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(ancestor)?;
        let metadata = handle.metadata()?;
        if !metadata.is_dir() || paths::is_reparse_point(&metadata) {
            return Err(ProviderError::InvalidPath);
        }
        handles.push(handle);
    }
    Ok(handles)
}

pub(super) fn inspect_exchange(
    path: &Path,
    cancel: &CancelToken,
    check_hardlinks: bool,
) -> Result<(), ProviderError> {
    inspect_tree(path, cancel, |file| {
        if check_hardlinks && is_media(file) {
            reject_hardlinks(file)?;
        }
        Ok(())
    })
}

pub(super) fn inspect_tree(
    path: &Path,
    cancel: &CancelToken,
    mut check_file: impl FnMut(&Path) -> Result<(), ProviderError>,
) -> Result<(), ProviderError> {
    // Open iterators, not a vector of entries (especially for large flat directories).
    let mut stack = vec![fs::read_dir(path)?];
    while let Some(entries) = stack.last_mut() {
        check_cancel(cancel)?;
        if let Some(item) = entries.next() {
            let item = item?;
            let meta = fs::symlink_metadata(item.path())?;
            if paths::is_reparse_point(&meta) {
                return Err(ProviderError::InvalidPath);
            }
            if meta.is_dir() {
                stack.push(fs::read_dir(item.path())?);
            } else if !meta.is_file() {
                return Err(ProviderError::InvalidPath);
            } else {
                check_file(&item.path())?;
            }
        } else {
            stack.pop();
        }
    }
    Ok(())
}

pub(super) fn reject_hardlinks(path: &Path) -> Result<(), ProviderError> {
    #[cfg(windows)]
    let links = {
        use std::{
            mem::MaybeUninit,
            os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        };
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let file = fs::File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || paths::is_reparse_point(&metadata) {
            return Err(ProviderError::InvalidPath);
        }
        let mut info = MaybeUninit::uninit();
        // SAFETY: file handle is live and info points to writable storage of the expected type.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: a successful call initialized the information structure.
        unsafe { info.assume_init().nNumberOfLinks }
    };
    #[cfg(unix)]
    let links = {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path)?.nlink()
    };
    if links != 1 {
        return Err(ProviderError::InvalidPath);
    }
    Ok(())
}
