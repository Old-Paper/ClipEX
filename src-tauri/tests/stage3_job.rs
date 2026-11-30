// 职责：在 Windows 验证 Sidecar Job 的进程树回收、启动环境和管道。
// 输入：当前测试程序衍生的隔离宿主、根进程和叶进程；不运行第三方程序。
// 输出：用已打开的进程句柄确认回收，并验证 stdout EOF 和退出闸门。
#[cfg(windows)]
fn main() {
    windows::run();
}

#[cfg(not(windows))]
fn main() {
    println!("stage3_job applies only to Windows");
}

#[cfg(windows)]
mod windows {
    use std::env;
    use std::fs;
    use std::io::{self, Read};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::process::{self, Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use clipex_lib::guard::job;
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetPriorityClass, OpenProcess, WaitForSingleObject,
        BELOW_NORMAL_PRIORITY_CLASS, PROCESS_SYNCHRONIZE,
    };

    const FIXTURE: &str = "CLIPEX_STAGE3_JOB_FIXTURE";
    const MODE: &str = "CLIPEX_STAGE3_JOB_MODE";
    const WAIT: Duration = Duration::from_secs(10);

    fn fixture_path() -> PathBuf {
        PathBuf::from(env::var_os(FIXTURE).expect("run via one of the owned-fixture tests"))
    }

    fn exe() -> PathBuf {
        env::current_exe().unwrap()
    }

    fn command(test: &str) -> Command {
        let mut command = Command::new(exe());
        command.args(["--fixture", test]);
        command
    }

    fn record_pid(dir: &Path, label: &str) {
        fs::write(dir.join(label), process::id().to_string()).unwrap();
    }

    fn await_value<T>(mut ready: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(value) = ready() {
                return value;
            }
            assert!(Instant::now() < deadline, "fixture did not become ready");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn live_process(dir: &Path, label: &str) -> OwnedHandle {
        let pid = await_value(|| fs::read_to_string(dir.join(label)).ok()?.parse().ok());
        // SAFETY: PID belongs to the owned fixture; failure is a null handle.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        assert!(!handle.is_null(), "{label}: {}", io::Error::last_os_error());
        // SAFETY: OpenProcess returned a new handle owned by this test.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        assert_eq!(wait(&handle, Duration::ZERO), WAIT_TIMEOUT, "{label}");
        handle
    }

    fn wait(handle: &OwnedHandle, timeout: Duration) -> u32 {
        // SAFETY: the caller holds the process handle for the duration of the wait.
        unsafe { WaitForSingleObject(handle.as_raw_handle(), timeout.as_millis() as u32) }
    }

    struct Host(Child);

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn verify_cleanup(mode: &str) {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host(
            command("fixture_host")
                .env(FIXTURE, dir.path())
                .env(MODE, mode)
                .env("fFrEpOrT", "must-not-reach-fixture")
                .spawn()
                .unwrap(),
        );
        let root = live_process(dir.path(), "root.pid");
        let leaf = live_process(dir.path(), "leaf.pid");
        if mode == "hard_exit" {
            host.0.kill().unwrap();
        } else {
            fs::write(dir.path().join("release"), []).unwrap();
        }
        assert_eq!(wait(&root, WAIT), WAIT_OBJECT_0, "root {mode}");
        assert_eq!(wait(&leaf, WAIT), WAIT_OBJECT_0, "leaf {mode}");
        let status = await_value(|| host.0.try_wait().unwrap());
        assert_eq!(status.success(), mode != "hard_exit");
    }

    pub(super) fn run() {
        let mut args = env::args().skip(1);
        if args.next().as_deref() == Some("--fixture") {
            match args.next().as_deref() {
                Some("fixture_host") => fixture_host(),
                Some("fixture_root") => fixture_root(),
                Some("fixture_leaf") => fixture_leaf(),
                Some("fixture_sleep") => fixture_sleep(),
                other => panic!("unknown fixture mode: {other:?}"),
            }
            return;
        }
        for (mode, label) in [
            ("drop", "dropping one job reclaims its tree"),
            ("cancel", "cancellation reclaims the tree"),
            (
                "shutdown",
                "shutdown reclaims all jobs and rejects new spawns",
            ),
            (
                "hard_exit",
                "forcibly terminating the owner reclaims its tree",
            ),
        ] {
            verify_cleanup(mode);
            println!("stage3_job: {label} ... ok");
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(job::spawn(&dir.path().join("absent.exe"), ["ignore"]).is_err());
        println!("stage3_job: invalid executable fails closed ... ok");
        println!("stage3_job: 5 passed; 0 skipped");
    }

    fn fixture_host() {
        let dir = fixture_path();
        job::lower_priority().unwrap();
        // SAFETY: the pseudo-handle denotes only the current fixture host.
        assert_eq!(
            unsafe { GetPriorityClass(GetCurrentProcess()) },
            BELOW_NORMAL_PRIORITY_CLASS
        );
        let root = job::spawn(&exe(), ["--fixture", "fixture_root"]).unwrap();
        let second = job::spawn(&exe(), ["--fixture", "fixture_sleep"]).unwrap();
        await_value(|| dir.join("release").is_file().then_some(()));
        assert!(
            second.try_wait().unwrap().is_none(),
            "the second task was not alive"
        );
        let mode = env::var(MODE).unwrap();
        let mut root = root;
        let mut stdout = root.stdout.take().unwrap();
        match mode.as_str() {
            "drop" => drop(root),
            "cancel" => root.kill(),
            "shutdown" => {
                job::stop_all();
                assert_eq!(
                    job::spawn(&exe(), ["--fixture", "fixture_sleep"])
                        .err()
                        .unwrap()
                        .kind(),
                    io::ErrorKind::Interrupted,
                );
                await_value(|| second.try_wait().unwrap());
            }
            _ => panic!("hard_exit must kill the fixture host before release"),
        }
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut output = String::new();
            let _ = send.send(stdout.read_to_string(&mut output).map(|_| output));
        });
        let output = receive
            .recv_timeout(WAIT)
            .expect("stdout did not reach EOF")
            .unwrap();
        assert!(output.contains("managed fixture stdout"), "{output:?}");
        if mode != "shutdown" {
            assert!(
                second.try_wait().unwrap().is_none(),
                "closing one job affected the other"
            );
        }
    }

    fn fixture_root() {
        let dir = fixture_path();
        assert!(env::var_os("FFREPORT").is_none());
        // SAFETY: check the priority of the current fixture only.
        assert_eq!(
            unsafe { GetPriorityClass(GetCurrentProcess()) },
            BELOW_NORMAL_PRIORITY_CLASS
        );
        println!("managed fixture stdout");
        record_pid(&dir, "root.pid");
        let _leaf = command("fixture_leaf")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_secs(45));
    }

    fn fixture_leaf() {
        record_pid(&fixture_path(), "leaf.pid");
        fixture_sleep();
    }

    fn fixture_sleep() {
        thread::sleep(Duration::from_secs(45));
    }
}
