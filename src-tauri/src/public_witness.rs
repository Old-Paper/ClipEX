// 职责：仅为显式公网见证验证空的临时用户、程序副本及单次 marker。
// 输入：media_smoke 已核验的 TEMP/UUID 根、独立命令行开关、固定目录和 marker。
// 输出：贯穿会话的目录固定句柄；不签发网页输入授权、调试端口或网络例外。
use crate::{folders::paths::PinnedDir, media::paths::is_reparse_point, media_smoke::Isolation};
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MARKER: &[u8] = b"clipex-public-portal-witness-v1";
pub(crate) struct Witness {
    pub(crate) library: PathBuf,
    pub(crate) stage: PathBuf,
    _pins: Vec<PinnedDir>,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid fresh public portal witness",
    )
}

fn allowed_key(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    !(key.starts_with("CLIPEX_") || key.starts_with("WEBVIEW2_"))
        || matches!(
            key.as_str(),
            "CLIPEX_MEDIA_SMOKE_ROOT" | "WEBVIEW2_USER_DATA_FOLDER"
        )
}

fn read_marker(root: &Path) -> io::Result<()> {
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
    let file = options.open(root.join("public-witness.marker"))?;
    let meta = file.metadata()?;
    if !meta.is_file() || is_reparse_point(&meta) || meta.len() != MARKER.len() as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(MARKER.len() as u64 + 1).read_to_end(&mut bytes)?;
    if bytes != MARKER {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn requested(isolation: Option<&Isolation>) -> io::Result<Option<Witness>> {
    if !env::args_os().any(|a| a == "--public-portal-witness") {
        return Ok(None);
    }
    let root = isolation
        .and_then(|s| s.data.parent())
        .ok_or_else(invalid)?;
    if !env::vars_os().all(|(key, _)| allowed_key(&key)) {
        return Err(invalid());
    }
    if fs::canonicalize(env::current_exe()?)? != fs::canonicalize(root.join("ClipEX.exe"))?
        || is_reparse_point(&fs::symlink_metadata(root.join("ClipEX.exe"))?)
    {
        return Err(invalid());
    }
    for (key, dir) in [("LOCALAPPDATA", "local"), ("APPDATA", "roaming")] {
        if env::var_os(key).as_deref() != Some(root.join(dir).as_os_str()) {
            return Err(invalid());
        }
    }
    let witness = fresh_tree(root)?;
    Ok(Some(witness))
}

fn fresh_tree(root: &Path) -> io::Result<Witness> {
    let mut pins = vec![PinnedDir::existing(root).map_err(|_| invalid())?];
    read_marker(root)?;
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        if ![
            "ClipEX.exe",
            "public-witness.marker",
            "data",
            "webview",
            "local",
            "roaming",
            "stage-temp",
            "FixtureLibrary",
        ]
        .iter()
        .any(|expected| name == *expected)
        {
            return Err(invalid());
        }
    }
    let library = root.join("FixtureLibrary");
    let stage = root.join("stage-temp");
    for dir in [
        "data",
        "webview",
        "local",
        "roaming",
        "stage-temp",
        "FixtureLibrary/Saved",
    ] {
        let path = root.join(dir);
        pins.push(PinnedDir::existing(&path).map_err(|_| invalid())?);
        if fs::read_dir(path)?.next().is_some() {
            return Err(invalid());
        }
    }
    if fs::read_dir(&library)?.count() != 1 {
        return Err(invalid());
    }
    // Atomic one-shot reservation also rejects competing launches with the same profile.
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("public-witness.used"))?;
    Ok(Witness {
        library,
        stage,
        _pins: pins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_other_modes_and_debug_overrides() {
        for name in [
            "clipex_portal_phase4",
            "CLIPEX_PORTAL_SMOKE_URL",
            "CLIPEX_AI_SMOKE",
            "CLIPEX_MCP_SMOKE",
            "CLIPEX_HOST_SMOKE_CDP",
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        ] {
            assert!(!allowed_key(OsStr::new(name)));
        }
    }
    #[test]
    fn only_fresh_tree_with_fixed_marker_is_accepted_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "data",
            "webview",
            "local",
            "roaming",
            "stage-temp",
            "FixtureLibrary/Saved",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        assert!(fresh_tree(root).is_err());
        fs::write(root.join("public-witness.marker"), b"invalid").unwrap();
        assert!(fresh_tree(root).is_err());
        fs::write(root.join("public-witness.marker"), MARKER).unwrap();
        let seeded = root.join("data/library.db");
        fs::write(&seeded, b"not a fresh profile").unwrap();
        assert!(fresh_tree(root).is_err());
        fs::remove_file(seeded).unwrap();
        assert!(fresh_tree(root).is_ok());
        assert!(fresh_tree(root).is_err());
    }
}
