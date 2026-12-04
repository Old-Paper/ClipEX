// 职责：逐工具解析自定义、安装侧车及绝对 PATH，并校验版本和 fd 输入协议。
// 输入：固定工具类型、可信本机路径、取消令牌和总期限。
// 输出：有来源和具体失败原因的诊断；不执行脚本或用户提供的参数。
use crate::cancel::CancelToken;
use crate::media::probe::{inspect_tool, ToolError};
use crate::models::{
    MediaEngineSource as Source, MediaToolFailure as Failure, MediaToolHealth, MediaToolKind,
};
use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) fn failure(source: Source, path: Option<&Path>, why: Failure) -> MediaToolHealth {
    MediaToolHealth {
        source,
        path: path.map(|p| p.to_string_lossy().into_owned()),
        version: None,
        license: None,
        available: false,
        fd_protocol: false,
        failure: Some(why),
        message: why.message().into(),
    }
}

pub(super) fn valid_path(tool: MediaToolKind, path: &Path) -> bool {
    let expected = format!("{}{}", tool.name(), env::consts::EXE_SUFFIX);
    local(path)
        && path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(&*OsStr::new(&expected)))
}

fn local(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        path.is_absolute()
            && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        path.is_absolute()
    }
}

pub(super) fn resolve(
    tool: MediaToolKind,
    custom: Option<&Path>,
    sidecar: Option<&Path>,
    path: &OsStr,
    cancel: &CancelToken,
) -> MediaToolHealth {
    let deadline = Instant::now() + Duration::from_secs(5);
    if let Some(custom) = custom {
        return inspect(tool, Source::Custom, custom, deadline, cancel);
    }
    let filename = format!("{}{}", tool.name(), env::consts::EXE_SUFFIX);
    let dirs = sidecar
        .map(|p| (Source::Bundled, p.to_owned()))
        .into_iter()
        .chain(env::split_paths(path).map(|dir| (Source::Path, dir)));
    let mut first_issue: Option<MediaToolHealth> = None;
    let mut seen = HashSet::<PathBuf>::new();
    for (source, dir) in dirs {
        if cancel.is_cancelled() {
            return failure(Source::None, None, Failure::Cancelled);
        }
        if Instant::now() >= deadline {
            break;
        }
        if !local(&dir) || !seen.insert(dir.clone()) {
            continue;
        }
        let mut checked = inspect(tool, source, &dir.join(&filename), deadline, cancel);
        if checked.available {
            if let Some(issue) = &first_issue {
                checked.message = format!("已回退使用可用工具。此前检查：{}", issue.message);
            }
            return checked;
        }
        if checked.failure != Some(Failure::Missing) && first_issue.is_none() {
            first_issue = Some(checked);
        }
    }
    first_issue.unwrap_or_else(|| failure(Source::None, None, Failure::Missing))
}

fn inspect(
    tool: MediaToolKind,
    source: Source,
    path: &Path,
    deadline: Instant,
    cancel: &CancelToken,
) -> MediaToolHealth {
    if !valid_path(tool, path) {
        return failure(source, Some(path), Failure::InvalidExecutable);
    }
    let canonical = match path.canonicalize() {
        Ok(p) if local(&p) => p,
        Ok(_) => return failure(source, Some(path), Failure::InvalidExecutable),
        Err(e) => return failure(source, Some(path), io_failure(&e)),
    };
    if !canonical.is_file() {
        return failure(source, Some(path), Failure::InvalidExecutable);
    }
    let run = |arg| {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(2));
        inspect_tool(&canonical, arg, remaining, cancel).map_err(|e| match e {
            ToolError::Missing => Failure::Missing,
            ToolError::Denied => Failure::PermissionDenied,
            ToolError::TimedOut => Failure::TimedOut,
            ToolError::Cancelled => Failure::Cancelled,
            ToolError::Failed => Failure::InvalidExecutable,
        })
    };
    let version = match run("-version") {
        Ok(bytes) => bytes,
        Err(why) => return failure(source, Some(path), why),
    };
    let text = String::from_utf8_lossy(&version);
    let Some(version) = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix(&format!("{} version ", tool.name())))
        .and_then(|line| line.split_ascii_whitespace().next())
        .filter(|s| s.len() <= 160 && s.chars().all(|c| c.is_ascii_graphic()))
    else {
        return failure(source, Some(path), Failure::InvalidExecutable);
    };
    let protocol = run("-protocols").and_then(|bytes| {
        let text = String::from_utf8_lossy(&bytes);
        text.split_once("Input:")
            .and_then(|(_, rest)| rest.split_once("Output:"))
            .filter(|(input, _)| input.lines().any(|line| line.trim() == "fd"))
            .map(|_| ())
            .ok_or(Failure::IncompatibleProtocol)
    });
    let reason = protocol.err();
    MediaToolHealth {
        source,
        path: Some(canonical.to_string_lossy().into_owned()),
        version: Some(version.into()),
        license: license(&text),
        fd_protocol: reason.is_none(),
        available: reason.is_none(),
        failure: reason,
        message: reason
            .map_or("版本与 fd 输入协议检查通过。", Failure::message)
            .into(),
    }
}

fn io_failure(err: &std::io::Error) -> Failure {
    if err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(225 | 226 | 577 | 1260))
    {
        Failure::PermissionDenied
    } else if err.kind() == std::io::ErrorKind::NotFound {
        Failure::Missing
    } else {
        Failure::InvalidExecutable
    }
}

fn license(text: &str) -> Option<String> {
    let flags: Vec<_> = text
        .lines()
        .find_map(|s| s.strip_prefix("configuration:"))?
        .split_ascii_whitespace()
        .collect();
    let license = if flags.contains(&"--enable-nonfree") {
        "nonfree（不可再分发）"
    } else {
        match (
            flags.contains(&"--enable-gpl"),
            flags.contains(&"--enable-version3"),
        ) {
            (true, true) => "GPL-3.0-or-later",
            (true, false) => "GPL-2.0-or-later",
            (false, true) => "LGPL-3.0-or-later",
            (false, false) => "LGPL-2.1-or-later",
        }
    };
    Some(license.into())
}
