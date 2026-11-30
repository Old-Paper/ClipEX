// 职责：通过冻结的 Windows Job 启动 Rclone 并轮询取消。
// 输入：可信绝对执行路径、私有配置、代理和受控的参数向量。
// 输出：有界、可取消的输出，进程树关闭后才返回。
use std::{
    ffi::OsString,
    fs::File,
    path::PathBuf,
    io::{self, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use super::session::Config;
use crate::sync::{
    engine::progress::{Reporter, Update},
    progress, rclone_relay,
};
use crate::{
    cancel::CancelToken,
    guard,
    sync::{provider::ProviderError, proxy::ResolvedProxy},
};

pub(super) const POLL: Duration = Duration::from_millis(30);
const LIST_LIMIT: usize = 8 * 1024 * 1024;

const BASE_PREFIX: &[&str] = &[
    "--config",
    "",
    "--ask-password=false",
    "--buffer-size",
    "16M",
    "--transfers",
    "1",
    "--checkers",
    "1",
    "--use-json-log",
    "--multi-thread-streams",
    "0",
    "--retries",
    "1",
    "--low-level-retries",
    "1",
];

pub(in crate::sync) const OBSERVED_PREFIX: &[&str] = &[
    "--config",
    "",
    "--ask-password=false",
    "--buffer-size",
    "16M",
    "--transfers",
    "1",
    "--checkers",
    "1",
    "--use-json-log",
    "--stats",
    "500ms",
    "--stats-log-level",
    "NOTICE",
    "--multi-thread-streams",
    "0",
    "--retries",
    "1",
    "--low-level-retries",
    "1",
];

pub(super) enum Output {
    Ignore,
    Progress(Reporter),
    Json(Vec<u8>),
    File { file: File, remaining: u64 },
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Ignore | Self::Progress(_) => Ok(bytes.len()),
            Self::Json(retained) if retained.len() + bytes.len() <= LIST_LIMIT => {
                retained.write(bytes)
            }
            Self::Json(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "rclone listing exceeds limit",
            )),
            Self::File { file, remaining } if bytes.len() as u64 <= *remaining => {
                let written = file.write(bytes)?;
                *remaining -= written as u64;
                Ok(written)
            }
            Self::File { .. } => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "rclone read exceeds limit",
            )),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::File { file, .. } => file.flush(),
            _ => Ok(()),
        }
    }
}

pub(super) fn run(
    exe: &Path,
    args: Vec<OsString>,
    config: &Config,
    proxy: &ResolvedProxy,
    output: Output,
    cancel: &CancelToken,
    operation: &CancelToken,
) -> Result<Output, ProviderError> {
    let cancelled = || cancel.is_cancelled() || operation.is_cancelled();
    if cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let observed = matches!(&output, Output::Progress(_));
    let mut flags: Vec<OsString> = if observed { OBSERVED_PREFIX } else { BASE_PREFIX }
        .iter()
        .map(OsString::from)
        .collect();
    flags[1] = config.path.as_os_str().to_owned();
    flags.extend(args);
    let program = if observed {
        let relay = relay_path()?;
        flags.insert(0, exe.as_os_str().to_owned());
        flags.insert(0, rclone_relay::MODE.into());
        relay
    } else {
        exe.to_owned()
    };
    let (http, https) = proxy.child_proxies();
    let mut child = guard::with_rclone_env(http, https, Some(&config.password), || {
        guard::job::spawn(&program, &flags)
    })
    .map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => ProviderError::RcloneMissing,
        io::ErrorKind::Interrupted => ProviderError::Cancelled,
        _ => ProviderError::RcloneStartFailed,
    })?;
    let stdout = child
        .stdout
        .take()
        .ok_or(ProviderError::RcloneOutputFailed)?;
    let failed = Arc::new(AtomicBool::new(false));
    let reader = thread::Builder::new()
        .name("clipex-rclone-output".into())
        .spawn({
            let failed = Arc::clone(&failed);
            move || {
                let mut pipe = io::BufReader::new(stdout);
                let mut output = output;
                let result = match &output {
                    Output::Progress(report) => progress::drain(&mut pipe, |stats| report(Update::Stats(stats))),
                    _ => io::copy(&mut pipe, &mut output).and_then(|_| output.flush()),
                };
                failed.store(result.is_err(), Ordering::Release);
                result.map(|_| output)
            }
        })
        .map_err(|_| ProviderError::RcloneOutputFailed)?;
    let status = loop {
        if cancelled() {
            break Err(ProviderError::Cancelled);
        }
        if failed.load(Ordering::Acquire) {
            break Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) => (),
            Err(_) => break Err(ProviderError::RcloneWaitFailed),
        }
        thread::sleep(POLL);
    };
    // Close the Job before joining so an inherited descendant cannot hold stdout open.
    child.kill();
    if !matches!(status, Ok(Some(_))) {
        // Give root process termination a short bounded window to release private config handles.
        for _ in 0..100 {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(POLL);
        }
    }
    // Job closure normally releases the pipe immediately; never wait unbounded on a bad handle.
    let drain_deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !reader.is_finished() && std::time::Instant::now() < drain_deadline {
        thread::sleep(POLL);
    }
    let output = reader.is_finished().then(|| reader.join());
    if cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let status = status?;
    let output = output
        .ok_or(ProviderError::RcloneOutputFailed)?
        .map_err(|_| ProviderError::RcloneOutputFailed)?
        .map_err(|err| match err.kind() {
            io::ErrorKind::InvalidData => ProviderError::Integrity,
            _ => ProviderError::RcloneOutputFailed,
        })?;
    // Do not classify from stderr: message text can contain a user-controlled object name.
    match status.and_then(|status| status.code()) {
        Some(0) => {
            if let Output::Progress(report) = &output {
                report(Update::FinishedCommand);
            }
            Ok(output)
        }
        Some(rclone_relay::MISSING) if observed => Err(ProviderError::RcloneMissing),
        Some(rclone_relay::START_FAILED) if observed => Err(ProviderError::RcloneStartFailed),
        Some(rclone_relay::WAIT_FAILED) if observed => Err(ProviderError::RcloneWaitFailed),
        Some(3) => Err(ProviderError::RcloneDirectoryMissing),
        Some(code) => Err(ProviderError::RcloneExit(code)),
        None => Err(ProviderError::RcloneWaitFailed),
    }
}

fn relay_path() -> Result<PathBuf, ProviderError> {
    #[cfg(all(test, windows))]
    if let Some(path) = std::env::var_os("CLIPEX_TEST_STATS_RELAY") {
        return Ok(PathBuf::from(path));
    }
    std::env::current_exe().map_err(|_| ProviderError::RcloneStartFailed)
}

#[cfg(all(test, windows))]
#[path = "rclone_command_tests.rs"]
mod tests;
