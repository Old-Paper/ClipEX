// 职责：遍历挂载根并收集可安全比较的文件观测。
// 输入：已验证的绝对根路径与取消令牌。
// 输出：有序快照及未完成项；有错误时禁止据此推断缺失。
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    cancel::CancelToken,
    db::index::{check_cancel, Location},
    models::IpcError,
};

use super::{
    fingerprint::Stamp,
    ignore_rules::{ignored_name_for_scan, ignored_path_for_scan, is_ignored_path},
    paths::{is_reparse_point, path_key, resolve_current_file},
};

pub(super) struct Observation {
    pub path: PathBuf,
    pub location: Location,
}

pub(super) fn walk(
    root: &Path,
    ignore_sidecar_files: bool,
    cancel: &CancelToken,
) -> Result<(BTreeMap<String, Observation>, u32), IpcError> {
    if is_ignored_path(root, true) {
        return Ok((BTreeMap::new(), 0));
    }
    let mut directories = Vec::from([root.to_path_buf()]);
    let mut files = BTreeMap::new();
    let mut deferred = 0u32;
    while let Some(dir) = directories.pop() {
        check_cancel(cancel)?;
        let items = match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() && !is_reparse_point(&m) => fs::read_dir(&dir),
            _ => {
                deferred += 1;
                continue;
            }
        };
        let items = match items {
            Ok(items) => items,
            Err(e) if dir == root => return Err(e.into()),
            Err(_) => {
                deferred += 1;
                continue;
            }
        };
        for item in items {
            check_cancel(cancel)?;
            let Ok(item) = item else {
                deferred += 1;
                continue;
            };
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                deferred += 1;
                continue;
            };
            if is_reparse_point(&meta)
                || ignore(
                    &item.file_name().to_string_lossy(),
                    &meta,
                    ignore_sidecar_files,
                )
            {
                continue;
            }
            if meta.is_dir() {
                directories.push(path);
            } else if meta.is_file() {
                match observe(root, &path, &meta) {
                    Ok(o) if !files.contains_key(&o.location.path_key) => {
                        files.insert(o.location.path_key.clone(), o);
                    }
                    _ => deferred += 1,
                }
            }
        }
    }
    Ok((files, deferred))
}

pub(super) fn observe(
    root: &Path,
    path: &Path,
    meta: &fs::Metadata,
) -> Result<Observation, IpcError> {
    let invalid = || IpcError::new("invalid_path", "Unrepresentable file path");
    let rel = path.strip_prefix(root).map_err(|_| invalid())?;
    let canonical = resolve_current_file(root, rel)?;
    let stamp = Stamp::from_metadata(meta)?;
    if Stamp::from_metadata(&canonical.metadata()?)? != stamp {
        return Err(IpcError::new(
            "file_changed",
            "File changed during enumeration",
        ));
    }
    Ok(Observation {
        path: canonical.clone(),
        location: Location {
            path_key: path_key(&canonical)?,
            rel_path: rel
                .to_str()
                .ok_or_else(invalid)?
                .replace(std::path::MAIN_SEPARATOR, "/"),
            file_name: path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(invalid)?
                .into(),
            stamp,
            file_created: super::fingerprint::created_at(meta),
        },
    })
}

pub(super) fn ignore(name: &str, meta: &fs::Metadata, ignore_sidecar_files: bool) -> bool {
    let junk = [
        "thumbs.db",
        "desktop.ini",
        ".ds_store",
        "$recycle.bin",
        "system volume information",
        crate::folders::TRASH_DIR,
    ];
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x6 != 0 {
            return true;
        }
    }
    ignored_name_for_scan(name, meta.is_dir(), ignore_sidecar_files)
        || junk.iter().any(|item| name.eq_ignore_ascii_case(item))
}

pub(super) fn ignore_live_path(path: &Path, ignore_sidecars: bool) -> bool {
    ignored_path_for_scan(path, false, ignore_sidecars)
        || path.components().any(|part| {
            let part = part.as_os_str().to_string_lossy();
            part.eq_ignore_ascii_case(crate::folders::TRASH_DIR)
                || part.eq_ignore_ascii_case("$recycle.bin")
                || part.eq_ignore_ascii_case("system volume information")
                || part.to_ascii_lowercase().starts_with(".clipex-")
        })
}

pub(super) fn pin_leaf(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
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
    options.open(path)
}
