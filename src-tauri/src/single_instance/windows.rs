// 职责：用 Windows 内核对象仲裁主实例并发送无载荷唤醒。
// 输入：应用数据目录和唤醒回调。
// 输出：进程生命周期锁及阻塞监听，或已通知主实例的二次启动判定。
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
    sync::Arc,
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForMultipleObjects, INFINITE},
};

pub(super) struct Primary {
    _lock: OwnedHandle,
    stop: Arc<OwnedHandle>,
    listener: Option<JoinHandle<()>>,
}

impl Primary {
    pub(super) fn claim(
        directory: &Path,
        on_wake: impl Fn() + Send + 'static,
    ) -> io::Result<Option<Self>> {
        fs::create_dir_all(directory)?;
        let directory = directory.canonicalize()?;
        let mut hash = Sha256::new();
        for unit in directory.as_os_str().encode_wide() {
            hash.update(unit.to_le_bytes());
        }
        let key = format!("Global\\com.paperex.clipex.{:x}", hash.finalize());
        let wake_name = wide(&format!("{key}.wake"));
        let lock_name = wide(&format!("{key}.lock"));

        // Create the auto-reset event first: a launch during bootstrap can signal
        // immediately, even before the primary's listener or window is ready.
        let wake = owned(unsafe { CreateEventW(ptr::null(), 0, 0, wake_name.as_ptr()) })?;
        let raw_lock = unsafe { CreateMutexW(ptr::null(), 0, lock_name.as_ptr()) };
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let lock = owned(raw_lock)?;
        if existed {
            signal(&wake)?;
            return Ok(None);
        }

        let stop = Arc::new(owned(unsafe {
            CreateEventW(ptr::null(), 1, 0, ptr::null())
        })?);
        let listener_stop = stop.clone();
        let listener = thread::Builder::new()
            .name("clipex-instance-wake".into())
            .spawn(move || {
                let handles = [listener_stop.as_raw_handle(), wake.as_raw_handle()];
                // Stop wins if both events are ready. Wait consumes one wake signal.
                loop {
                    let result =
                        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    if result != WAIT_OBJECT_0 + 1 {
                        break;
                    }
                    on_wake();
                }
            })?;
        Ok(Some(Self {
            _lock: lock,
            stop,
            listener: Some(listener),
        }))
    }

    pub(super) fn stop_listening(&mut self) {
        if let Some(listener) = self.listener.take() {
            if signal(&self.stop).is_ok() {
                let _ = listener.join();
            }
        }
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        self.stop_listening();
    }
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(Some(0)).collect()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

fn signal(handle: &OwnedHandle) -> io::Result<()> {
    if unsafe { SetEvent(handle.as_raw_handle()) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, sync::mpsc, time::Duration};

    const CHILD_DIR: &str = "CLIPEX_TEST_INSTANCE_DIR";

    #[test]
    fn secondary_process() {
        let local = tempfile::tempdir().unwrap();
        let inherited = std::env::var_os(CHILD_DIR);
        let directory = inherited.as_deref().map_or(local.path(), Path::new);
        let claim = Primary::claim(directory, || {}).unwrap();
        assert_eq!(claim.is_none(), inherited.is_some());
    }

    #[test]
    fn one_primary_per_directory_with_cross_process_wake_and_reclaim() {
        let first = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let primary = Primary::claim(first.path(), move || tx.send(()).unwrap())
            .unwrap()
            .unwrap();
        let _independent = Primary::claim(other.path(), || {}).unwrap().unwrap();
        assert!(rx.try_recv().is_err());

        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "single_instance::windows::tests::secondary_process",
            ])
            .env(CHILD_DIR, first.path().join("."))
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(primary);
        assert!(Primary::claim(first.path(), || {}).unwrap().is_some());
    }
}
