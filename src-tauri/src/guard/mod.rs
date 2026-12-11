// 职责：组织资源守护的纯状态机、系统采样、取消与 Windows Sidecar 管理。
// 输入：应用设置、系统进程/资源快照和后台任务申请。
// 输出：预算换算、守护运行时以及独立的 Windows Job 接口。
pub mod budget;
pub mod idle;
#[cfg(windows)]
pub mod job;
#[cfg(windows)]
mod job_args;
pub mod monitor;
mod runtime;
mod sample;
pub mod webview_memory;

pub use budget::{
    budget_bytes, v8_old_space_mib, BUILTIN_EDITOR_PROCESSES, PRESSURE_ENTER_PERCENT,
    PRESSURE_EXIT_PERCENT,
};
#[cfg(windows)]
pub(crate) use job_args::with_rclone_env;
pub use runtime::Guard;
