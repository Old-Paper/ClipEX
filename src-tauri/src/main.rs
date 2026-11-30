// 职责：Windows 桌面可执行入口。
// 输入：Tauri 常规启动或内部 Rclone / 静帧子进程模式。
// 输出：桌面应用或 Job 内子进程退出码；发布版隐藏控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = clipex_lib::media::still_worker::run_if_requested() {
        std::process::exit(code);
    }
    if let Some(code) = clipex_lib::sync::rclone_relay::run_if_requested() {
        std::process::exit(code);
    }
    clipex_lib::run()
}
