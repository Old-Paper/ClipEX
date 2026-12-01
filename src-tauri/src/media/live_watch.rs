// 职责：以 Windows 目录通知监听已挂载根，不枚举目录或轮询文件。
// 输入：已验证的绝对根路径与非阻塞路径投递回调。
// 输出：新增、写入及重命名目的路径；移除挂载时取消等待并回收线程。
#[cfg(windows)]
pub(crate) use native::LiveWatch;

#[cfg(not(windows))]
pub(crate) struct LiveWatch;

#[cfg(not(windows))]
impl LiveWatch {
    pub(crate) fn new(_: impl Fn(std::path::PathBuf) + Send + Sync + 'static) -> Self {
        Self
    }

    pub(crate) fn set_roots(&self, _: impl IntoIterator<Item = std::path::PathBuf>) {}

    pub(crate) fn shutdown(&self) {}
}

#[cfg(windows)]
#[path = "live_watch_paths.rs"]
mod paths;

#[cfg(all(windows, test))]
#[path = "live_watch_tests.rs"]
mod tests;

#[cfg(windows)]
mod native {
    use super::paths::for_each_path;
    use std::{
        collections::{HashMap, HashSet},
        io,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        path::{Path, PathBuf},
        ptr,
        sync::{mpsc, Arc, Mutex},
        thread::{self, JoinHandle},
    };
    use windows_sys::Win32::{
        Foundation::{
            ERROR_IO_PENDING, ERROR_NOTIFY_ENUM_DIR, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
        },
        Storage::FileSystem::{
            CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::{
            Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE},
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        },
    };

    type OnPath = Arc<dyn Fn(PathBuf) + Send + Sync>;
    const BUFFER_WORDS: usize = 8192; // DWORD aligned, 32 KiB (under the SMB 64 KiB limit).

    pub(crate) struct LiveWatch {
        roots: Mutex<Option<HashMap<PathBuf, RootWatch>>>,
        on_path: OnPath,
    }

    impl LiveWatch {
        /// The callback must enqueue without blocking and must not call this watcher's lifecycle methods.
        pub(crate) fn new(on_path: impl Fn(PathBuf) + Send + Sync + 'static) -> Self {
            Self {
                roots: Mutex::new(Some(HashMap::new())),
                on_path: Arc::new(on_path),
            }
        }

        /// Reconcile a snapshot of authorized roots. Unopenable roots can retry on the next snapshot.
        pub(crate) fn set_roots(&self, roots: impl IntoIterator<Item = PathBuf>) {
            let desired: HashSet<_> = roots
                .into_iter()
                .filter(|root| {
                    root.is_absolute() && root.to_str().is_some_and(|s| !s.contains('\0'))
                })
                .collect();
            let mut roots = self.roots.lock().unwrap();
            let Some(active) = roots.as_mut() else {
                return;
            };
            active.retain(|path, watch| desired.contains(path) && watch.is_running());
            for path in desired {
                if let std::collections::hash_map::Entry::Vacant(entry) = active.entry(path) {
                    if let Ok(watch) = RootWatch::start(entry.key(), self.on_path.clone()) {
                        entry.insert(watch);
                    }
                }
            }
        }

        pub(crate) fn shutdown(&self) {
            drop(self.roots.lock().unwrap().take());
        }
    }

    impl Drop for LiveWatch {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    struct RootWatch {
        stop: Arc<OwnedHandle>,
        thread: Option<JoinHandle<()>>,
    }

    impl RootWatch {
        fn is_running(&self) -> bool {
            self.thread
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
        }

        fn start(root: &Path, on_path: OnPath) -> io::Result<Self> {
            let stop = Arc::new(event()?);
            let worker_stop = stop.clone();
            let root = root.to_owned();
            let (ready, started) = mpsc::channel();
            let thread = thread::Builder::new()
                .name("clipex-live-watch".into())
                .spawn(move || run(root, &worker_stop, on_path, ready))?;
            let watch = Self {
                stop,
                thread: Some(thread),
            };
            started
                .recv()
                .unwrap_or_else(|_| Err(io::Error::other("watcher startup interrupted")))?;
            Ok(watch)
        }
    }

    impl Drop for RootWatch {
        fn drop(&mut self) {
            // The event stays owned until the waiter drains the cancelled I/O and exits.
            if unsafe { SetEvent(self.stop.as_raw_handle()) } != 0 {
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
        }
    }

    fn event() -> io::Result<OwnedHandle> {
        let raw = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    fn open(root: &Path) -> io::Result<OwnedHandle> {
        let wide: Vec<_> = root.as_os_str().encode_wide().chain(Some(0)).collect();
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED | FILE_FLAG_OPEN_REPARSE_POINT,
                ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    fn run(
        root: PathBuf,
        stop: &OwnedHandle,
        on_path: OnPath,
        ready: mpsc::Sender<io::Result<()>>,
    ) {
        let (dir, changed) = match open(&root).and_then(|dir| Ok((dir, event()?))) {
            Ok(handles) => handles,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let mut ready = Some(ready);
        let mut buffer = Box::new([0u32; BUFFER_WORDS]);
        let handles = [stop.as_raw_handle(), changed.as_raw_handle()];
        let raw = dir.as_raw_handle();
        loop {
            let mut op = OVERLAPPED {
                hEvent: changed.as_raw_handle(),
                ..Default::default()
            };
            let result = submit(raw, &mut op, &mut buffer[..]);
            if let Some(ready) = ready.take() {
                if let Err(err) = result {
                    let _ = ready.send(Err(err));
                    break;
                }
                if ready.send(Ok(())).is_err() {
                    drain(raw, &mut op);
                    break;
                }
            } else if result.is_err() {
                break;
            }
            // Stop wins when both handles are signaled. Also drain on wait failure.
            if unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) }
                != WAIT_OBJECT_0 + 1
            {
                drain(raw, &mut op);
                break;
            }
            let mut bytes = 0;
            if unsafe { GetOverlappedResult(raw, &op, &mut bytes, 1) } == 0 {
                if io::Error::last_os_error().raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                    continue;
                }
                break;
            }
            if bytes as usize <= size_of_val(&*buffer) {
                // The operation has completed, so the buffer is no longer shared with the kernel.
                let events = unsafe {
                    std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes as usize)
                };
                for_each_path(events, |relative| on_path(root.join(relative)));
            }
        }
    }

    fn submit(dir: HANDLE, op: &mut OVERLAPPED, buffer: &mut [u32]) -> io::Result<()> {
        // Both allocations stay live and unmoved until completion or cancellation is drained.
        if unsafe {
            ReadDirectoryChangesW(
                dir,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer) as u32,
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE,
                ptr::null_mut(),
                op,
                None,
            )
        } == 0
        {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(err);
            }
        }
        Ok(())
    }

    fn drain(dir: HANDLE, op: &mut OVERLAPPED) {
        let mut bytes = 0;
        unsafe {
            CancelIoEx(dir, op);
            GetOverlappedResult(dir, op, &mut bytes, 1);
        }
    }
}
