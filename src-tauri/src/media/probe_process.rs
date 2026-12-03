// 职责：按优先级查找 FFmpeg 工具，并以有界时间及输出启动。
// 输入：受信的 Sidecar 目录、绝对 PATH 目录、固定参数和取消令牌。
// 输出：已验证工具的绝对路径，或成功进程的限量 stdout。
use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;

pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const RENDER_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ToolError {
    TimedOut,
    Cancelled,
    Failed,
}

use ToolError::{Cancelled, Failed, TimedOut};

#[derive(Debug, Default)]
pub(crate) struct MediaTools {
    pub(super) ffprobe: Option<PathBuf>,
    pub(super) ffmpeg: Option<PathBuf>,
}

impl MediaTools {
    pub(crate) fn discover(sidecar_dir: Option<&Path>, cancel: &CancelToken) -> Self {
        Self::discover_with_path(
            sidecar_dir,
            &env::var_os("PATH").unwrap_or_default(),
            cancel,
        )
    }

    pub(crate) fn discover_with_path(
        sidecar_dir: Option<&Path>,
        path: &std::ffi::OsStr,
        cancel: &CancelToken,
    ) -> Self {
        Self {
            ffprobe: find("ffprobe", sidecar_dir, path, cancel, true),
            ffmpeg: find("ffmpeg", sidecar_dir, path, cancel, true),
        }
    }

    pub(crate) fn discover_ffprobe(
        sidecar_dir: Option<&Path>,
        cancel: &CancelToken,
    ) -> Option<PathBuf> {
        find(
            "ffprobe",
            sidecar_dir,
            &env::var_os("PATH").unwrap_or_default(),
            cancel,
            false,
        )
    }

    pub(crate) fn discover_ffmpeg(
        sidecar_dir: Option<&Path>,
        cancel: &CancelToken,
    ) -> Option<PathBuf> {
        find(
            "ffmpeg",
            sidecar_dir,
            &env::var_os("PATH").unwrap_or_default(),
            cancel,
            false,
        )
    }

    pub(crate) fn can_render_audio(&self) -> bool {
        self.available()
    }

    pub(crate) fn available(&self) -> bool {
        self.ffprobe.is_some() && self.ffmpeg.is_some()
    }
}

fn find(
    name: &str,
    sidecar_dir: Option<&Path>,
    path: &std::ffi::OsStr,
    cancel: &CancelToken,
    seekable: bool,
) -> Option<PathBuf> {
    let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
    let banner = format!("{name} version ");
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let mut checked = std::collections::HashSet::new();
    for dir in sidecar_dir
        .into_iter()
        .map(Path::to_path_buf)
        .chain(env::split_paths(path))
    {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            break;
        }
        if !dir.is_absolute() {
            continue;
        }
        let Ok(candidate) = dir.join(&exe).canonicalize() else {
            continue;
        };
        if !candidate.is_file() || !checked.insert(candidate.clone()) {
            continue;
        }
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(2));
        if run(&candidate, &["-version".into()], timeout, 64 * 1024, cancel)
            .is_some_and(|output| output.starts_with(banner.as_bytes()))
            && (!seekable || supports_fd(&candidate, deadline, cancel))
        {
            return Some(candidate);
        }
    }
    None
}

fn supports_fd(path: &Path, deadline: Instant, cancel: &CancelToken) -> bool {
    let timeout = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(2));
    run(path, &["-protocols".into()], timeout, 64 * 1024, cancel).is_some_and(|bytes| {
        let text = String::from_utf8_lossy(&bytes);
        text.split_once("Input:")
            .and_then(|(_, rest)| rest.split_once("Output:"))
            .is_some_and(|(input, _)| input.lines().any(|line| line.trim() == "fd"))
    })
}

pub(crate) fn run(
    executable: &Path,
    args: &[OsString],
    timeout: Duration,
    max_stdout: usize,
    cancel: &CancelToken,
) -> Option<Vec<u8>> {
    capture(executable, args, timeout, max_stdout, cancel, None).ok()
}

pub(super) fn run_source(
    executable: &Path,
    args: &[OsString],
    timeout: Duration,
    max_stdout: usize,
    cancel: &CancelToken,
    mut source: &File,
) -> Result<Vec<u8>, ToolError> {
    source.seek(SeekFrom::Start(0)).map_err(|_| Failed)?;
    capture(executable, args, timeout, max_stdout, cancel, Some(source))
}

fn capture(
    executable: &Path,
    args: &[OsString],
    timeout: Duration,
    max_stdout: usize,
    cancel: &CancelToken,
    source: Option<&File>,
) -> Result<Vec<u8>, ToolError> {
    let deadline = Instant::now() + timeout;
    running(deadline, cancel)?;
    if !executable.is_absolute() {
        return Err(Failed);
    }
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    // FFREPORT can request file writes even without the -report flag.
    command.env_remove("FFREPORT");
    platform::capture(command, deadline, max_stdout, cancel, source)
}

fn running(deadline: Instant, cancel: &CancelToken) -> Result<(), ToolError> {
    if cancel.is_cancelled() {
        Err(Cancelled)
    } else if Instant::now() >= deadline {
        Err(TimedOut)
    } else {
        Ok(())
    }
}

const POLL: Duration = Duration::from_millis(15);

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::io::{self, Read};
    use std::ptr;
    use std::{fs::File as ChildStdout, os::windows::io::AsRawHandle};

    const ERROR_BROKEN_PIPE: i32 = 109;
    const ERROR_NO_DATA: i32 = 232;

    #[link(name = "kernel32")]
    extern "system" {
        fn PeekNamedPipe(
            pipe: *mut c_void,
            buffer: *mut c_void,
            buffer_size: u32,
            bytes_read: *mut u32,
            total_bytes_available: *mut u32,
            bytes_left_this_message: *mut u32,
        ) -> i32;
    }

    pub(super) fn capture(
        command: Command,
        deadline: Instant,
        max_stdout: usize,
        cancel: &CancelToken,
        source: Option<&File>,
    ) -> Result<Vec<u8>, ToolError> {
        let mut child = crate::guard::job::spawn_with_input(
            Path::new(command.get_program()),
            command.get_args(),
            source,
        )
        .map_err(|_| Failed)?;
        let output = (|| {
            let mut stdout = child.stdout.take().ok_or(Failed)?;
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 8192];
            loop {
                running(deadline, cancel)?;
                // Check exit before peeking so the final peek sees all output written by the child.
                let status = child.try_wait().map_err(|_| Failed)?;
                let count = available(&stdout).ok_or(Failed)?;
                if count > max_stdout.saturating_sub(bytes.len()) {
                    return Err(Failed);
                }
                if count > 0 {
                    let len = count.min(buffer.len());
                    // Only this thread reads, so no other consumer can take the available bytes.
                    let read = stdout.read(&mut buffer[..len]).map_err(|_| Failed)?;
                    if read == 0 {
                        return Err(Failed);
                    }
                    bytes.extend_from_slice(&buffer[..read]);
                } else if let Some(status) = status {
                    return status.success().then_some(bytes).ok_or(Failed);
                } else {
                    thread::sleep(POLL);
                }
            }
        })();
        if output.is_err() {
            // Closing the Job terminates the whole tree; do not wait on pipe
            // EOF that a descendant could keep open.
            let _ = child.kill();
        }
        output
    }

    fn available(stdout: &ChildStdout) -> Option<usize> {
        let mut count = 0;
        // SAFETY: stdout owns the live pipe handle; only the initialized count pointer is used.
        let success = unsafe {
            PeekNamedPipe(
                stdout.as_raw_handle(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut count,
                ptr::null_mut(),
            )
        };
        if success != 0 {
            Some(count as usize)
        } else {
            match io::Error::last_os_error().raw_os_error() {
                Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA) => Some(0),
                _ => None,
            }
        }
    }
}

#[cfg(not(windows))]
#[path = "probe_process_portable.rs"]
mod platform;
