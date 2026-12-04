// 职责：定义挂载库的目录监听接口，按平台选择 Windows 实现。
// 输入：已验证的绝对根路径与非阻塞通知回调。
// 输出：单路径变化（包括改名旧侧）或整根通知丢失信号。
use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum Notice {
    Path {
        root: PathBuf,
        path: PathBuf,
        renamed_from: Option<PathBuf>,
        modified_only: bool,
    },
    Rescan {
        root: PathBuf,
    },
}

#[cfg(windows)]
#[path = "live_watch_native.rs"]
mod native;
#[cfg(windows)]
pub(crate) use native::LiveWatch;

#[cfg(not(windows))]
pub(crate) struct LiveWatch;

#[cfg(not(windows))]
impl LiveWatch {
    pub(super) fn new(_: impl Fn(Notice) + Send + Sync + 'static) -> Self {
        Self
    }

    pub(crate) fn set_roots(&self, _: impl IntoIterator<Item = PathBuf>) {}

    pub(crate) fn shutdown(&self) {}
}

#[cfg(windows)]
#[path = "live_watch_paths.rs"]
mod paths;

#[cfg(all(windows, test))]
#[path = "live_watch_tests.rs"]
mod tests;
