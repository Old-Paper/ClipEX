// 职责：校验静帧子进程参数并消费继承的只读句柄。
// 输入：Windows 标准输入和固定档位、私有暂存文件参数。
// 输出：固定状态码；不接受原件路径、不重开原件。
use super::super::{paths::is_reparse_point, still_contract::StillError, still_decode};
use super::ARG;
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    path::Path,
};

fn valid_stage(path: &Path) -> bool {
    let Some(bucket) = path.parent() else {
        return false;
    };
    let Some(root) = bucket.parent() else {
        return false;
    };
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or("");
    let shard = bucket.file_name().and_then(OsStr::to_str).unwrap_or("");
    name.starts_with(".preview-")
        && name.ends_with(".webp")
        && shard.len() == 2
        && shard
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && root.ends_with(Path::new("cache/media_preview"))
        && [Some(bucket), Some(root), root.parent()]
            .into_iter()
            .all(|dir| {
                dir.and_then(|dir| dir.symlink_metadata().ok())
                    .is_some_and(|m| m.is_dir() && !is_reparse_point(&m))
            })
}

pub fn run_if_requested() -> Option<i32> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(ARG)) {
        return None;
    }
    let rest: Vec<OsString> = args.collect();
    Some(match rest.as_slice() {
        [ext, to, tier] if valid_stage(Path::new(to)) => {
            let edge = match tier.to_str() {
                Some("360") => 360,
                Some("2048") => 2048,
                _ => return Some(StillError::Decode.exit_code()),
            };
            let stdin = std::io::stdin();
            let mut handle = std::ptr::null_mut();
            // SAFETY: Duplicate the inherited read-only handle; Rust stdin retains ownership.
            let input = unsafe {
                let me = GetCurrentProcess();
                if DuplicateHandle(
                    me,
                    stdin.as_raw_handle(),
                    me,
                    &mut handle,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                ) == 0
                {
                    return Some(StillError::Unavailable.exit_code());
                }
                File::from_raw_handle(handle)
            };
            std::panic::catch_unwind(|| {
                still_decode::encode(input, ext.to_str().unwrap_or_default(), Path::new(to), edge)
            })
            .unwrap_or(Err(StillError::Decode))
            .map_or_else(StillError::exit_code, |_| 0)
        }
        _ => StillError::Unavailable.exit_code(),
    })
}
