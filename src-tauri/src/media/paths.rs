// 职责：验证挂载根与再次访问的文件，提供稳定的本机路径键。
// 输入：选中的目录、应用私有目录、数据库路径及文件系统元数据。
// 输出：保留原拼写的显示路径、规范路径键，以及禁止重解析点的 I/O 路径。
use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};

use crate::models::IpcError;

pub(crate) struct ValidatedRoot {
    pub(crate) display_path: String,
    pub(crate) path_key: String,
}

pub(crate) fn validate_root(selected: &Path, app_data: &Path) -> Result<ValidatedRoot, IpcError> {
    let canonical = canonical_directory(selected)?;
    reject_private_overlap(&canonical, app_data)?;
    if super::ignore_rules::is_ignored_path(&canonical, true) {
        return Err(IpcError::new("ignored_path", "此目录不参与素材索引。"));
    }
    // Ensure an actual directory enumeration can be opened before registering it.
    fs::read_dir(&canonical)?;
    Ok(ValidatedRoot {
        display_path: path_text(selected)?.to_owned(),
        path_key: path_key(&canonical)?,
    })
}

/// Reopen a persisted root without allowing it to redirect to another directory.
pub(crate) fn current_root(display_path: &str, expected_key: &str) -> Result<PathBuf, IpcError> {
    let canonical = canonical_directory(Path::new(display_path))?;
    if path_key(&canonical)? != expected_key {
        return Err(IpcError::new(
            "root_changed",
            "The mounted directory resolves to a different path.",
        ));
    }
    Ok(canonical)
}

pub(crate) fn reject_private_overlap(root: &Path, app_data: &Path) -> Result<(), IpcError> {
    // Resolve the private side too, including installations where the data path is redirected.
    let private = path_key(&fs::canonicalize(app_data)?)?;
    if keys_overlap(&path_key(root)?, &private) {
        return Err(IpcError::new(
            "private_root",
            "The selected directory overlaps ClipEX's private data.",
        ));
    }
    Ok(())
}

/// Check every component below a freshly resolved root before exposing a file path.
/// This is a path-based check, not an atomic open against concurrent filesystem changes.
pub(crate) fn resolve_current_file(root: &Path, relative: &Path) -> Result<PathBuf, IpcError> {
    let expected_root = path_key(root)?;
    let root = canonical_directory(root)?;
    if path_key(&root)? != expected_root {
        return Err(IpcError::new(
            "root_changed",
            "The mounted directory resolves to a different path.",
        ));
    }
    let mut components = relative.components().peekable();
    if components.peek().is_none() {
        return Err(invalid_path());
    }
    let mut target = root;
    while let Some(Component::Normal(name)) = components.next() {
        validate_component(name)?;
        target.push(name);
        let meta = plain_metadata(&target)?;
        if components.peek().is_none() {
            if !meta.is_file() {
                return Err(IpcError::new(
                    "not_a_file",
                    "The indexed path is not a regular file.",
                ));
            }
            let canonical = fs::canonicalize(&target)?;
            if path_key(&canonical)? != path_key(&target)? {
                return Err(invalid_path());
            }
            return Ok(canonical);
        }
        if !meta.is_dir() {
            return Err(invalid_path());
        }
    }
    Err(invalid_path())
}

pub(crate) fn is_reparse_point(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(crate) fn keys_overlap(left: &str, right: &str) -> bool {
    fn contains(parent: &str, child: &str) -> bool {
        child.strip_prefix(parent).is_some_and(|suffix| {
            suffix.is_empty() || parent.ends_with('/') || suffix.starts_with('/')
        })
    }
    contains(left, right) || contains(right, left)
}

/// Serialize an absolute, lexically clean path. Callers must resolve it before using it as identity.
pub(crate) fn path_key(path: &Path) -> Result<String, IpcError> {
    if !path.is_absolute() {
        return Err(invalid_path());
    }
    let mut components = path.components();
    let mut key = String::new();
    #[cfg(windows)]
    {
        use std::path::Prefix::{Disk, VerbatimDisk, VerbatimUNC, UNC};
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err(invalid_path());
        };
        match prefix.kind() {
            Disk(drive) | VerbatimDisk(drive) => {
                key.push(char::from(drive.to_ascii_lowercase()));
                key.push_str(":/");
            }
            UNC(server, share) | VerbatimUNC(server, share) => {
                validate_component(server)?;
                validate_component(share)?;
                key.push_str("//");
                key.push_str(&path_text(Path::new(server))?.to_lowercase());
                key.push('/');
                key.push_str(&path_text(Path::new(share))?.to_lowercase());
            }
            _ => return Err(invalid_path()),
        }
    }
    if components.next() != Some(Component::RootDir) {
        return Err(invalid_path());
    }
    #[cfg(not(windows))]
    key.push('/');
    for component in components {
        let Component::Normal(name) = component else {
            return Err(invalid_path());
        };
        validate_component(name)?;
        if !key.ends_with('/') {
            key.push('/');
        }
        let text = path_text(Path::new(name))?;
        #[cfg(windows)]
        key.push_str(&text.to_lowercase());
        #[cfg(not(windows))]
        key.push_str(text);
    }
    Ok(key)
}

fn canonical_directory(path: &Path) -> Result<PathBuf, IpcError> {
    path_key(path)?;
    // symlink_metadata only inspects the final segment. Check ancestors in traversal order
    // before canonicalize, which would otherwise hide junctions and directory symlinks.
    let mut ancestors: Vec<_> = path
        .ancestors()
        .filter(|ancestor| ancestor.is_absolute())
        .collect();
    while let Some(ancestor) = ancestors.pop() {
        if !plain_metadata(ancestor)?.is_dir() {
            return Err(IpcError::new(
                "not_a_directory",
                "The selected path is not a directory.",
            ));
        }
    }
    let canonical = fs::canonicalize(path)?;
    path_key(&canonical)?;
    Ok(canonical)
}

fn plain_metadata(path: &Path) -> Result<Metadata, IpcError> {
    let meta = fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            IpcError::new("path_not_found", "The indexed path no longer exists.")
        } else {
            error.into()
        }
    })?;
    if is_reparse_point(&meta) {
        return Err(IpcError::new(
            "reparse_point",
            "Symbolic links and reparse points are not indexed.",
        ));
    }
    Ok(meta)
}

fn validate_component(name: &std::ffi::OsStr) -> Result<(), IpcError> {
    let text = path_text(Path::new(name))?;
    if text.is_empty() || text == "." || text == ".." || text.contains('\0') {
        return Err(invalid_path());
    }
    #[cfg(windows)]
    if text.contains([':', '/', '\\']) || text.ends_with(['.', ' ']) {
        return Err(invalid_path());
    }
    Ok(())
}

fn path_text(path: &Path) -> Result<&str, IpcError> {
    path.to_str().ok_or_else(invalid_path)
}

fn invalid_path() -> IpcError {
    IpcError::new(
        "invalid_path",
        "The path is not a supported filesystem path.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_checks_component_boundaries() {
        assert!(keys_overlap("c:/", "c:/media"));
        assert!(keys_overlap("//host/share", "//host/share/media"));
        assert!(keys_overlap("c:/media/day1", "c:/media"));
        assert!(keys_overlap("/media", "/media"));
        assert!(!keys_overlap("//host/share", "//host/shared"));
        assert!(!keys_overlap("/media", "/media-backup"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_drive_unc_and_verbatim_share_keys() {
        for (raw, key) in [
            (r"C:\Media\", "c:/media"),
            (r"c:/Media", "c:/media"),
            (r"\\?\C:\MEDIA", "c:/media"),
            (r"\\Host\Share", "//host/share"),
            (r"\\?\UNC\HOST\Share\Clips", "//host/share/clips"),
        ] {
            assert_eq!(path_key(Path::new(raw)).unwrap(), key);
        }
        for invalid in [r"C:Media", r"\Media", r"\\.\COM1", r"C:\Media\..\Escape"] {
            assert!(path_key(Path::new(invalid)).is_err());
        }
    }

    #[test]
    fn root_excludes_all_overlapping_private_paths() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let private = base.join("private");
        let child = private.join("thumbs");
        let media = base.join("media");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir(&media).unwrap();
        for forbidden in [&base, &private, &child] {
            assert!(validate_root(forbidden, &private).is_err());
        }
        let validated = validate_root(&media, &private).unwrap();
        assert_eq!(
            current_root(&validated.display_path, &validated.path_key).unwrap(),
            media
        );
    }

    #[test]
    fn file_resolution_rejects_non_file_and_escape() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        fs::create_dir(base.join("dir")).unwrap();
        fs::write(base.join("dir/clip.jpg"), b"clip").unwrap();
        assert_eq!(
            resolve_current_file(&base, Path::new("dir/clip.jpg")).unwrap(),
            base.join("dir").join("clip.jpg"),
        );
        for invalid in ["dir", "../clip.jpg", "dir/../clip.jpg", "", "/clip.jpg"] {
            assert!(resolve_current_file(&base, Path::new(invalid)).is_err());
        }
    }
}
