// 职责：为 Release 冒烟显式隔离应用数据和 WebView2 用户目录。
// 输入：受限命令行开关和位于系统临时目录下的新测试根。
// 输出：经过检查的本次测试路径；无开关时不改变正常安装的启动行为。
use std::{env, fs, io, path::PathBuf};

pub(crate) struct Isolation {
    pub data: PathBuf,
    pub webview: PathBuf,
}

pub(crate) fn requested() -> io::Result<Option<Isolation>> {
    if !env::args_os().any(|arg| arg == "--isolated-media-smoke") {
        return Ok(None);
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
    if env::var_os("WEBVIEW2_USER_DATA_FOLDER").as_deref() != Some(webview.as_os_str()) {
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
    Ok(Some(Isolation { data, webview }))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid isolated media smoke paths",
    )
}
