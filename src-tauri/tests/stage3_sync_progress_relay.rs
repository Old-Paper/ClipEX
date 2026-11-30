// 职责：验收原版 Rclone 的实时 stderr 统计通过冻结 Job 转发。
// 输入：Cargo 构建的桌面入口、明确指定的 Rclone 和合成离线目录。
// 输出：真实周期样本、镜像结果及取消后的进程树管道回收断言。
#![cfg(windows)]

use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use clipex_lib::guard::job;
use serde_json::Value;

fn run_relay(dir: &Path, exe: &Path, out: &str) -> job::JobChild {
    let config = dir.join("fixture.conf");
    fs::write(&config, "").unwrap();
    let mut args: Vec<OsString> = [
        "--clipex-rclone-stats-relay", "", "--config", "", "--ask-password=false",
        "--buffer-size", "16M", "--transfers", "1", "--checkers", "1", "--use-json-log",
        "--stats", "500ms", "--stats-log-level", "NOTICE", "--multi-thread-streams", "0",
        "--retries", "1", "--low-level-retries", "1", "sync", "", "", "--bwlimit", "512k",
    ].into_iter().map(Into::into).collect();
    args[1] = exe.as_os_str().to_owned();
    args[3] = config.into_os_string();
    args[23] = dir.join("isolated-source").into_os_string();
    args[24] = dir.join(out).into_os_string();
    let binary = Path::new(env!("CARGO_BIN_EXE_clipex"));
    job::spawn(binary, args).unwrap()
}

#[test]
fn rclone_stderr_streams_while_the_job_runs_then_closes_on_success_or_cancel() {
    let Some(exe) = std::env::var_os("CLIPEX_TEST_RCLONE").map(PathBuf::from) else {
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("isolated-source");
    let file = "private fixture filename.png";
    let size = 2 * 1024 * 1024;
    fs::create_dir(&source).unwrap();
    fs::write(source.join(file), vec![0x9a; size]).unwrap();
    for (target, cancel) in [("output-success", false), ("output-cancel", true)] {
        let mut child = run_relay(temp.path(), &exe, target);
        let stdout = child.stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(entry) = serde_json::from_str::<Value>(&line) {
                    if let Some(bytes) = entry["stats"]["bytes"].as_u64() {
                        if send.send(bytes).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        let bytes = receive.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(bytes < size as u64, "expected a periodic sample, not just the final summary");
        assert!(child.try_wait().unwrap().is_none());
        if cancel {
            child.kill();
        }
        let mut latest = bytes;
        let mut samples = 1;
        loop {
            match receive.recv_timeout(Duration::from_secs(6)) {
                Ok(bytes) => {
                    assert!(bytes >= latest);
                    latest = bytes;
                    samples += 1;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(err) => panic!("Job pipe failed to close: {err}"),
            }
        }
        reader.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        };
        if cancel {
            // Windows kill-on-close may return a zero status; no complete transfer survived.
            assert!(latest < size as u64);
            assert!(!temp.path().join(target).join(file).exists());
        } else {
            assert!(status.success());
            assert!(samples > 1);
            assert_eq!(latest, size as u64);
            assert_eq!(fs::read(temp.path().join(target).join(file)).unwrap().len(), size);
        }
    }
}
