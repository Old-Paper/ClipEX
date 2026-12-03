// 职责：将受 Job 约束的 Rclone 子进程 stderr 接到既有管道。
// 输入：内部模式、已选侧车绝对路径和受控传输参数。
// 输出：透传数字退出码；不使用 shell、不保存原始日志。
use std::{ffi::OsString, path::Path};

pub(super) const MODE: &str = "--clipex-rclone-stats-relay";
pub(super) const START_FAILED: i32 = 0x4358_0101;
pub(super) const WAIT_FAILED: i32 = 0x4358_0102;
pub(super) const MISSING: i32 = 0x4358_0103;

/// Internal executable entry, not an IPC command.
#[doc(hidden)]
pub fn run_if_requested() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.as_os_str() != MODE {
        return None;
    }
    Some(match args.next() {
        Some(exe) => relay(Path::new(&exe), args.collect()),
        None => START_FAILED,
    })
}

#[cfg(windows)]
fn relay(exe: &Path, args: Vec<OsString>) -> i32 {
    use std::{io, os::windows::io::AsHandle, os::windows::process::CommandExt};
    use windows_sys::Win32::System::{
        JobObjects::IsProcessInJob,
        Threading::{GetCurrentProcess, CREATE_NO_WINDOW},
    };

    let mut contained = 0;
    // SAFETY: pseudo-handle denotes this process; null means query any Job.
    if unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut contained) } == 0
        || contained == 0
        || !valid_command(exe, &args)
    {
        return START_FAILED;
    }
    let meta = match std::fs::symlink_metadata(exe) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return MISSING,
        Err(_) => return START_FAILED,
    };
    if !meta.is_file() || crate::media::paths::is_reparse_point(&meta) {
        return START_FAILED;
    }
    let output = match std::io::stdout().as_handle().try_clone_to_owned() {
        Ok(output) => output,
        Err(_) => return START_FAILED,
    };
    // No breakaway flag: the child inherits the app-owned kill-on-close Job.
    // Password/proxy remain exclusively in the environment inherited from the Job.
    // Keep this spawn non-interactive even when the relay is invoked in another Job.
    let result = std::process::Command::new(exe)
        .args(args)
        .env("RCLONE_ASK_PASSWORD", "false")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(output))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    match result {
        Ok(mut child) => child.wait().ok().and_then(|s| s.code()).unwrap_or(WAIT_FAILED),
        Err(err) if err.kind() == io::ErrorKind::NotFound => MISSING,
        Err(_) => START_FAILED,
    }
}

#[cfg(not(windows))]
fn relay(_: &Path, _: Vec<OsString>) -> i32 {
    START_FAILED
}

#[cfg(windows)]
fn valid_command(exe: &Path, args: &[OsString]) -> bool {
    if !exe.is_absolute()
        || !exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case("rclone.exe"))
    {
        return false;
    }
    let Some((head, _tail)) = args.split_at_checked(super::rclone::OBSERVED_PREFIX.len()) else {
        return false;
    };
    let mut fixed = head.iter().zip(super::rclone::OBSERVED_PREFIX).skip(2);
    head[0] == "--config"
        && Path::new(&head[1]).is_absolute()
        && fixed.all(|(actual, expected)| actual == expected)
        && args.get(head.len()).is_some_and(|verb| {
            ["sync", "copy", "bisync", "copyto"].iter().any(|name| verb == *name)
        })
}
