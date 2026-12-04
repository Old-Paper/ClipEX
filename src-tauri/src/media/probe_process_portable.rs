// 职责：实现非 Windows 开发环境的限时子进程捕获。
// 输入：固定命令、可选的已打开原件与取消令牌。
// 输出：限量 stdout 或明确的进程失败原因。
use super::*;
use std::io::Read;

pub(super) fn capture(
    mut command: Command,
    deadline: Instant,
    max_stdout: usize,
    cancel: &CancelToken,
    source: Option<&File>,
) -> Result<Vec<u8>, ToolError> {
    let output = tempfile::tempfile().map_err(|_| Failed)?;
    if let Some(source) = source {
        command.stdin(Stdio::from(source.try_clone().map_err(|_| Failed)?));
    }
    let mut child = command
        .stdout(Stdio::from(output.try_clone().map_err(|_| Failed)?))
        .spawn()
        .map_err(launch_error)?;
    let captured = (|| loop {
        running(deadline, cancel)?;
        if output.metadata().map_err(|_| Failed)?.len() > max_stdout as u64 {
            return Err(Failed);
        }
        if let Some(status) = child.try_wait().map_err(|_| Failed)? {
            if !status.success() {
                return Err(Failed);
            }
            let mut file = output.try_clone().map_err(|_| Failed)?;
            file.seek(SeekFrom::Start(0)).map_err(|_| Failed)?;
            let mut bytes = Vec::new();
            file.take(max_stdout as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Failed)?;
            return (bytes.len() <= max_stdout).then_some(bytes).ok_or(Failed);
        }
        thread::sleep(POLL);
    })();
    if captured.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    captured
}
