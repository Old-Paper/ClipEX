// 职责：为 Release 冒烟显式隔离应用数据和 WebView2 用户目录。
// 输入：受限命令行开关和位于系统临时目录下的新测试根。
// 输出：经过检查的本次测试路径；无开关时不改变正常安装的启动行为。
use std::{env, fs, io, path::PathBuf};

use crate::folders::paths::PinnedDir;

pub(crate) struct Isolation {
    // Both generations independently verify and pin these same profile paths.
    pub network: Option<Vec<PinnedDir>>,
    pub data: PathBuf,
    pub webview: PathBuf,
}

pub(crate) fn requested() -> io::Result<Option<Isolation>> {
    let network = env::args_os().any(|arg| arg == "--portal-network-smoke");
    if !env::args_os().any(|arg| arg == "--isolated-media-smoke") {
        // Even if a launcher loses its arguments, never open the real profile with this fixture.
        return if network || env::var_os("CLIPEX_NETWORK_SMOKE_ROOT").is_some() {
            Err(invalid())
        } else {
            Ok(None)
        };
    }
    if network != env::var_os("CLIPEX_NETWORK_SMOKE_ROOT").is_some() {
        return Err(invalid());
    }
    let root = PathBuf::from(env::var_os("CLIPEX_MEDIA_SMOKE_ROOT").ok_or_else(invalid)?);
    let temp = env::temp_dir().canonicalize()?;
    let parent = root.parent().ok_or_else(invalid)?.canonicalize()?;
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(invalid)?;
    let uuid = name.strip_prefix("clipex-step11a-").ok_or_else(invalid)?;
    let meta = fs::symlink_metadata(&root)?;
    if !root.is_absolute()
        || temp != parent
        || uuid::Uuid::parse_str(uuid).is_err()
        || !meta.is_dir()
        || crate::media::paths::is_reparse_point(&meta)
    {
        return Err(invalid());
    }
    let webview = root.join("webview");
    if !network && env::var_os("WEBVIEW2_USER_DATA_FOLDER").as_deref() != Some(webview.as_os_str())
    {
        return Err(invalid());
    }
    let data = root.join("data");
    for path in [&data, &webview] {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() && !crate::media::paths::is_reparse_point(&meta) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(invalid()),
        }
    }
    let network = network.then(|| network_dirs(&root)).transpose()?;
    Ok(Some(Isolation {
        data,
        webview,
        network,
    }))
}

fn network_key_allowed(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    !name.starts_with("WEBVIEW2_")
        && (!name.starts_with("CLIPEX_")
            || matches!(
                name.as_str(),
                "CLIPEX_MEDIA_SMOKE_ROOT" | "CLIPEX_NETWORK_SMOKE_ROOT"
            ))
}

fn network_arg_allowed(arg: &std::ffi::OsStr) -> bool {
    arg == "--isolated-media-smoke" || arg == "--portal-network-smoke"
}

fn network_dirs(root: &std::path::Path) -> io::Result<Vec<PinnedDir>> {
    // No other fixture, CDP or WebView2 override may affect production egress/policy.
    if !env::args_os().skip(1).all(|arg| network_arg_allowed(&arg))
        || !env::vars_os().all(|(key, _)| network_key_allowed(&key))
        || env::var_os("CLIPEX_NETWORK_SMOKE_ROOT").as_deref() != Some(root.as_os_str())
        || env::var_os("APPDATA").as_deref() != Some(root.join("roaming").as_os_str())
        || env::var_os("LOCALAPPDATA").as_deref() != Some(root.join("local").as_os_str())
    {
        return Err(invalid());
    }
    let pins = ["data", "webview", "roaming", "local"]
        .iter()
        .map(|dir| PinnedDir::existing(&root.join(dir)).map_err(|_| invalid()))
        .collect::<io::Result<Vec<_>>>()?;
    let exe = root.join("ClipEX.exe");
    let meta = fs::symlink_metadata(&exe)?;
    if !meta.is_file()
        || crate::media::paths::is_reparse_point(&meta)
        || env::current_exe()?.canonicalize()? != exe.canonicalize()?
    {
        return Err(invalid());
    }
    Ok(pins)
}

#[cfg(test)]
mod tests {
    use super::{network_arg_allowed, network_key_allowed};
    use std::ffi::OsStr;

    #[test]
    fn network_smoke_never_accepts_other_fixture_or_debug_overrides() {
        for key in [
            "Clipex_Portal_Smoke_URL",
            "CLIPEX_PORTAL_PHASE4",
            "CLIPEX_AI_SMOKE",
            "CLIPEX_MCP_SMOKE",
            "CLIPEX_STAGE_B_SMOKE",
            "CLIPEX_HOST_SMOKE_CDP",
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "WebView2_User_Data_Folder",
        ] {
            assert!(!network_key_allowed(OsStr::new(key)), "{key}");
        }
        for key in [
            "CLIPEX_MEDIA_SMOKE_ROOT",
            "CLIPEX_NETWORK_SMOKE_ROOT",
            "HTTPS_PROXY",
        ] {
            assert!(network_key_allowed(OsStr::new(key)), "{key}");
        }
        assert!(network_arg_allowed(OsStr::new("--isolated-media-smoke")));
        assert!(network_arg_allowed(OsStr::new("--portal-network-smoke")));
        assert!(!network_arg_allowed(OsStr::new("--public-portal-witness")));
        assert!(!network_arg_allowed(OsStr::new("--other-mode")));
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid isolated media smoke paths",
    )
}
