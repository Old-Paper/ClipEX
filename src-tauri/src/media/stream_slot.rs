// 职责：串行启动及回收预览 FFmpeg，限制 stdout 队列。
// 输入：已验证可执行路径、固定参数、世代取消和作业期限。
// 输出：可等待的退出结果；前一根进程确认退出前不允许下一次启动。
use std::ffi::OsString;
#[cfg(not(windows))]
use std::io::Write;
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex as SyncMutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;

use crate::cancel::CancelToken;

const POLL: Duration = Duration::from_millis(10);
const CHUNK: usize = 32 * 1024;
static SLOT: LazyLock<Arc<Mutex<()>>> = LazyLock::new(|| Arc::new(Mutex::new(())));
static REAP_FAILED: AtomicBool = AtomicBool::new(false);
static COUNTS: SyncMutex<(usize, usize)> = SyncMutex::new((0, 0));

pub(super) fn counts() -> (usize, usize) {
    *COUNTS.lock().unwrap_or_else(|p| p.into_inner())
}

pub(super) fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "preview cancelled")
}

pub(super) async fn enqueue<T, F>(
    generation: CancelToken,
    connection: CancelToken,
    work: F,
) -> io::Result<JoinHandle<io::Result<T>>>
where
    F: FnOnce(&Lease) -> io::Result<T> + Send + 'static,
    T: Send + 'static,
{
    let mut acquire = std::pin::pin!(Arc::clone(&SLOT).lock_owned());
    let guard = loop {
        if generation.is_cancelled() || connection.is_cancelled() {
            return Err(cancelled());
        }
        tokio::select! {
            guard = &mut acquire => break guard,
            () = tokio::time::sleep(POLL) => {}
        }
    };
    // The lease is owned by the blocking task even if the HTTP future is dropped.
    Ok(tokio::task::spawn_blocking(move || {
        let lease = Lease {
            _guard: guard,
            generation,
            connection,
        };
        lease.check()?;
        work(&lease)
    }))
}

pub(super) enum Output<'a> {
    Discard,
    Stream(&'a mpsc::Sender<Vec<u8>>),
    #[cfg(not(windows))]
    File(&'a mut (dyn Write + Send)),
}

pub(super) struct Lease {
    _guard: OwnedMutexGuard<()>,
    generation: CancelToken,
    connection: CancelToken,
}

impl Lease {
    pub(super) fn check(&self) -> io::Result<()> {
        if self.generation.is_cancelled() || self.connection.is_cancelled() {
            Err(cancelled())
        } else if REAP_FAILED.load(Ordering::Acquire) {
            Err(io::Error::other("preview process status unavailable"))
        } else {
            Ok(())
        }
    }

    pub(super) fn run(
        &self,
        executable: &Path,
        args: &[OsString],
        deadline: Duration,
        output: Output<'_>,
    ) -> io::Result<ExitStatus> {
        self.check()?;
        let (mut child, pipe) = Child::spawn(executable, args)?;
        COUNTS.lock().unwrap_or_else(|p| p.into_inner()).0 += 1;
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let reader = match output {
                Output::Discard => {
                    drop(pipe);
                    Ok(None)
                }
                output => std::thread::Builder::new()
                    .spawn_scoped(scope, || pump(pipe, output, &stop))
                    .map(Some),
            };
            if reader.is_err() {
                stop.store(true, Ordering::Release);
            }
            let start = Instant::now();
            let result = loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        COUNTS.lock().unwrap_or_else(|p| p.into_inner()).1 += 1;
                        break Ok(status);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        // Fail closed: no later job may spawn unless this root is observed dead.
                        REAP_FAILED.store(true, Ordering::Release);
                        break Err(error);
                    }
                }
                if let Err(error) = self.check() {
                    break Err(error);
                }
                if start.elapsed() >= deadline {
                    break Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "preview process timeout",
                    ));
                }
                if stop.load(Ordering::Acquire) {
                    break Err(cancelled());
                }
                std::thread::sleep(POLL);
            };
            // Kill descendants even after normal root exit, so they cannot hold the pipe open.
            child.kill();
            if result.is_err() {
                stop.store(true, Ordering::Release);
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => {
                            COUNTS.lock().unwrap_or_else(|p| p.into_inner()).1 += 1;
                            break;
                        }
                        Ok(None) => std::thread::sleep(POLL),
                        Err(_) => {
                            REAP_FAILED.store(true, Ordering::Release);
                            break;
                        }
                    }
                }
            }
            if let Some(reader) = reader? {
                // A normal EOF may precede the HTTP write of the last chunk. Poll cancellation
                // while it drains to avoid holding the slot for a stalled or stale consumer.
                while !reader.is_finished() {
                    if self.check().is_err() || start.elapsed() >= deadline {
                        stop.store(true, Ordering::Release);
                    }
                    std::thread::sleep(POLL);
                }
                reader
                    .join()
                    .map_err(|_| io::Error::other("preview pipe failed"))??;
            }
            result
        })
    }
}

fn pump(mut pipe: impl Read, mut output: Output<'_>, stop: &AtomicBool) -> io::Result<()> {
    let result = (|| {
        while !stop.load(Ordering::Acquire) {
            let mut chunk = vec![0; CHUNK];
            let len = pipe.read(&mut chunk)?;
            if len == 0 {
                break;
            }
            chunk.truncate(len);
            match &mut output {
                #[cfg(not(windows))]
                Output::File(file) => file.write_all(&chunk)?,
                Output::Stream(sender) => loop {
                    if stop.load(Ordering::Acquire) {
                        return Err(cancelled());
                    }
                    match sender.try_send(chunk) {
                        Ok(()) => break,
                        Err(mpsc::error::TrySendError::Full(pending)) => {
                            chunk = pending;
                            std::thread::sleep(POLL);
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => return Err(cancelled()),
                    }
                },
                Output::Discard => unreachable!(),
            }
        }
        Ok(())
    })();
    if result.is_err() {
        stop.store(true, Ordering::Release);
    }
    result
}

#[cfg(windows)]
struct Child(crate::guard::job::JobChild);
#[cfg(not(windows))]
struct Child(std::process::Child);

impl Child {
    #[cfg(windows)]
    fn spawn(executable: &Path, args: &[OsString]) -> io::Result<(Self, impl Read + Send)> {
        let mut child = crate::guard::job::spawn(executable, args)?;
        let pipe = child.stdout.take().expect("Job always creates stdout");
        Ok((Self(child), pipe))
    }

    #[cfg(not(windows))]
    fn spawn(executable: &Path, args: &[OsString]) -> io::Result<(Self, impl Read + Send)> {
        use std::process::{Command, Stdio};
        if !executable.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relative FFmpeg path",
            ));
        }
        let mut child = Command::new(executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = child.stdout.take().expect("FFmpeg stdout is piped");
        Ok((Self(child), pipe))
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    fn kill(&mut self) {
        #[cfg(windows)]
        self.0.kill();
        #[cfg(not(windows))]
        let _ = self.0.kill();
    }
}
