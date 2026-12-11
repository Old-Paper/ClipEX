// 职责：校验挂载内相对路径、固定 Windows 路径链并执行不覆盖的重命名。
// 输入：已登记根、用户目录名或相对路径、应用数据目录。
// 输出：不穿越重解析点的普通路径与路径守卫。
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    db::MediaRoot,
    media::paths::{is_reparse_point, path_key, reject_private_overlap},
    models::IpcError,
};

pub(crate) const TRASH: &str = ".clipex_trash";

pub(super) fn invalid() -> IpcError {
    IpcError::new(
        "invalid_folder_path",
        "路径必须是挂载根内的普通文件夹或文件。",
    )
}

pub(crate) fn name(value: &str) -> Result<(), IpcError> {
    if value.starts_with('.') {
        return Err(invalid());
    }
    component_name(value)
}

pub(super) fn component_name(value: &str) -> Result<(), IpcError> {
    let stem = value
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if value.trim().is_empty()
        || value.ends_with([' ', '.'])
        || value.encode_utf16().count() > 255
        || device
        || value
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        || [TRASH, "$recycle.bin", "system volume information"]
            .iter()
            .any(|item| value.eq_ignore_ascii_case(item))
    {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn relative(rel: &str) -> Result<&str, IpcError> {
    if !rel.is_empty() {
        for part in rel.split('/') {
            component_name(part)?;
        }
    }
    Ok(rel)
}

pub(super) fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

pub(crate) fn join(parent: &str, leaf: &str) -> String {
    if parent.is_empty() {
        leaf.into()
    } else {
        format!("{parent}/{leaf}")
    }
}

pub(super) fn key(rel: &str) -> String {
    if cfg!(windows) {
        rel.to_lowercase()
    } else {
        rel.to_owned()
    }
}

pub(super) fn suffix<'a>(ancestor: &str, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(ancestor)
        .filter(|s| s.is_empty() || s.starts_with('/'))
}

pub(super) fn ignored(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        is_reparse_point(meta) || meta.file_attributes() & 0x6 != 0
    }
    #[cfg(not(windows))]
    {
        is_reparse_point(meta)
    }
}

#[cfg(windows)]
pub(super) fn open_pinned(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[derive(Clone)]
pub(crate) struct PinnedDir {
    pub(crate) path: PathBuf,
    pub(crate) rel: String,
    #[cfg(windows)]
    _handles: Vec<std::sync::Arc<fs::File>>,
}

impl PinnedDir {
    fn component(&mut self, path: &Path, allow_hidden: bool) -> Result<(), IpcError> {
        #[cfg(windows)]
        let meta = {
            let handle = open_pinned(path)?;
            let meta = handle.metadata()?;
            self._handles.push(std::sync::Arc::new(handle));
            meta
        };
        #[cfg(not(windows))]
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || is_reparse_point(&meta) || (!allow_hidden && ignored(&meta)) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn root(root: &MediaRoot, data: &Path) -> Result<Self, IpcError> {
        let path = Path::new(&root.display_path);
        let checked = Self::existing(path)?;
        if path_key(&checked.path)? != root.path_key {
            return Err(invalid());
        }
        reject_private_overlap(&checked.path, data)?;
        Ok(checked)
    }

    pub(crate) fn existing(path: &Path) -> Result<Self, IpcError> {
        path_key(path)?;
        let mut checked = Self {
            path: PathBuf::new(),
            rel: String::new(),
            #[cfg(windows)]
            _handles: Vec::new(),
        };
        let parts: Vec<_> = path.ancestors().filter(|p| p.is_absolute()).collect();
        for part in parts.into_iter().rev() {
            checked.component(part, true)?;
        }
        checked.path = fs::canonicalize(path)?;
        if path_key(&checked.path)? != path_key(path)? {
            return Err(invalid());
        }
        Ok(checked)
    }

    pub(crate) fn descend(&mut self, rel: &str) -> Result<(), IpcError> {
        relative(rel)?;
        if !rel.is_empty() {
            for part in rel.split('/') {
                name(part)?;
                self.child(part, false)?;
            }
        }
        Ok(())
    }

    pub(crate) fn child(&mut self, leaf: &str, internal: bool) -> Result<(), IpcError> {
        let next = self.path.join(leaf);
        self.component(&next, internal)?;
        let canonical = fs::canonicalize(&next)?;
        if path_key(&canonical)? != path_key(&next)? {
            return Err(invalid());
        }
        let real_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(invalid)?;
        self.rel = join(&self.rel, real_name);
        self.path = canonical;
        Ok(())
    }
}

pub(crate) fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

pub(super) fn source(
    parent: &PinnedDir,
    leaf: &str,
    directory: bool,
    internal: bool,
) -> Result<PathBuf, IpcError> {
    if directory && !internal {
        name(leaf)?;
    }
    let raw = parent.path.join(leaf);
    let meta = fs::symlink_metadata(&raw)?;
    if is_reparse_point(&meta)
        || (!internal && ignored(&meta))
        || !(if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        })
    {
        return Err(invalid());
    }
    let canonical = fs::canonicalize(&raw)?;
    if path_key(&canonical)? != path_key(&raw)? {
        return Err(invalid());
    }
    Ok(canonical)
}

pub(crate) fn timestamp(value: std::time::SystemTime) -> Option<String> {
    let duration = value.duration_since(std::time::UNIX_EPOCH).ok()?;
    time::OffsetDateTime::from_unix_timestamp_nanos(duration.as_nanos().try_into().ok()?)
        .ok()?
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}
