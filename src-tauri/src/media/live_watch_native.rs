// 职责：打开 Windows 挂载根、驱动重叠目录通知并释放原生资源。
// 输入：已授权根路径快照、目录通知回调及关闭事件。
// 输出：以根为范围的单路径更新与通知丢失信号。
use super::{
    paths::{for_each_path, Kind},
    Notice,
};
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
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    },
    System::{
        Threading::{
            CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
        },
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
    },
};

type OnNotice = Arc<dyn Fn(Notice) + Send + Sync>;
const BUFFER_WORDS: usize = 8192; // DWORD aligned, 32 KiB (under the SMB 64 KiB limit).

pub(crate) struct LiveWatch {
    roots: Mutex<Option<HashMap<PathBuf, RootWatch>>>,
    on_notice: OnNotice,
}

impl LiveWatch {
    /// The callback must enqueue without blocking and must not call this watcher's lifecycle methods.
    pub(in crate::media) fn new(on_notice: impl Fn(Notice) + Send + Sync + 'static) -> Self {
        Self {
            roots: Mutex::new(Some(HashMap::new())),
            on_notice: Arc::new(on_notice),
        }
    }

    /// Reconcile a snapshot of authorized roots. Unopenable roots can retry on the next snapshot.
    pub(crate) fn set_roots(&self, roots: impl IntoIterator<Item = PathBuf>) {
        let desired: HashSet<_> = roots
            .into_iter()
            .filter(|root| root.is_absolute() && root.to_str().is_some_and(|s| !s.contains('\0')))
            .collect();
        let mut roots = self.roots.lock().unwrap();
        let Some(active) = roots.as_mut() else {
            return;
        };
        let mut retired = std::mem::take(active);
        for path in desired {
            if retired.get(&path).is_some_and(RootWatch::is_running) {
                let watch = retired.remove(&path).unwrap();
                active.insert(path, watch);
            } else if let Ok(watch) = RootWatch::start(&path, self.on_notice.clone()) {
                active.insert(path, watch);
            } else {
                (self.on_notice)(Notice::Rescan { root: path });
            }
        }
        drop(roots);
        drop(retired);
    }

    pub(crate) fn shutdown(&self) {
        let retired = self.roots.lock().unwrap().take();
        drop(retired);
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

    fn start(root: &Path, on_notice: OnNotice) -> io::Result<Self> {
        let stop = Arc::new(event()?);
        let worker_stop = stop.clone();
        let root = root.to_owned();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("clipex-live-watch".into())
            .spawn(move || run(root, &worker_stop, on_notice, ready))?;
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
    on_notice: OnNotice,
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
    let rescan = || on_notice(Notice::Rescan { root: root.clone() });
    loop {
        let mut op = OVERLAPPED {
            hEvent: changed.as_raw_handle(),
            ..Default::default()
        };
        let result = submit(raw, &mut op, &mut buffer[..]);
        if let Err(err) = result {
            // The I/O may complete inline with a loss code; rearm after signaling it.
            if err.raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                rescan();
                // Guard against a pathological provider immediately returning loss repeatedly.
                if unsafe { WaitForSingleObject(handles[0], 100) } != WAIT_OBJECT_0 {
                    continue;
                }
            }
            if let Some(ready) = ready.take() {
                let _ = ready.send(Err(err));
            } else if unsafe { WaitForSingleObject(handles[0], 0) } != WAIT_OBJECT_0 {
                rescan();
            }
            break;
        }
        if ready
            .take()
            .is_some_and(|ready| ready.send(Ok(())).is_err())
        {
            drain(raw, &mut op);
            break;
        }
        // Stop wins when both handles are signaled. Also drain on wait failure.
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if wait != WAIT_OBJECT_0 + 1 {
            drain(raw, &mut op);
            if wait != WAIT_OBJECT_0 {
                rescan();
            }
            break;
        }
        let mut bytes = 0;
        if unsafe { GetOverlappedResult(raw, &op, &mut bytes, 1) } == 0 {
            let err = io::Error::last_os_error();
            rescan();
            if err.raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                continue;
            }
            break;
        }
        if bytes == 0 || bytes as usize > size_of_val(&*buffer) {
            rescan();
            continue;
        }
        // The operation has completed, so the buffer is no longer shared with the kernel.
        let events =
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes as usize) };
        if for_each_path(events, |relative, old, kind| {
            if kind == Kind::UnpairedDestination {
                // A missing old side may be in another buffer. Reconcile before inventing an ID.
                rescan();
                return;
            }
            on_notice(Notice::Path {
                root: root.clone(),
                path: root.join(relative),
                renamed_from: old.map(|relative| root.join(relative)),
                modified_only: kind == Kind::Modified,
            });
        })
        .is_err()
        {
            rescan();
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
                | FILE_NOTIFY_CHANGE_DIR_NAME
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
