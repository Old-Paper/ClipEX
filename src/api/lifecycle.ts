// 职责：从本地主窗口显式请求 ClipEX 的进程生命周期操作。
// 输入：用户在设置中发出的重启或彻底退出操作。
// 输出：Rust IPC 请求结果；不通过关闭窗口或刷新页面模拟退出。
import { invoke } from "@tauri-apps/api/core";

export const restartClipEx = () => invoke<void>("restart_clipex");
export const quitClipEx = () => invoke<void>("quit_clipex");
