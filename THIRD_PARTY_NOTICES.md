<!-- 职责：说明 ClipEX 所调用外部工具的来源与许可。 -->
<!-- 输入：上游项目的下载入口与许可证。 -->
<!-- 输出：外部工具获取方法和再分发注意事项。 -->
# 第三方声明

ClipEX 自有代码采用 [MIT 许可证](LICENSE)。ClipEX 以独立子进程调用下列工具，不把它们链接到主程序。本仓库不提交第三方可执行文件；官方 Windows x64 NSIS 安装包附带 Rclone 和 FFmpeg/FFprobe。单文件 `ClipEX.exe` 不附带这些工具。

## FFmpeg 与 FFprobe

- **用途**：媒体信息探测、缩略图和部分音视频预览。
- **安装包**：FFmpeg 与 FFprobe 8.1.4 安装到 `sidecar/media-lgpl/`，与它们使用的共享 DLL 一同安装，不依赖系统 `PATH`。应用可以在媒体引擎设置中选用兼容的外部程序；单文件版或开发版可从 [FFmpeg 上游下载页](https://ffmpeg.org/download.html#build-windows)选取同一构建中的两个程序。
- **许可与替换**：随附的 FFmpeg 使用 [LGPL 2.1 或更高版本](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html)，未启用 GPL、version3 或 nonfree 组件，不含 `libx264`。用户可以修改或替换独立程序及其共享 DLL，并可为调试这些修改而进行逆向工程。各 DLL 的许可和专利声明详见[随附声明](src-tauri/licenses/THIRD_PARTY_NOTICES.md)及安装目录中的完整文本。可选外部构建的条款以其实际配置及发行方声明为准；参见 [FFmpeg 官方许可说明](https://ffmpeg.org/legal.html)。
- **对应源码**：安装目录同处提供 [FFmpeg 8.1.4 原始源码归档](https://www.ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz)、六个依赖的对应源码归档、构建补丁、脚本、输入锁和构建配置。完整文件名及 SHA-256 见[发布清单](src-tauri/media-sidecar.lock.json)，复建步骤见 [Windows 发布构建](docs/WINDOWS_RELEASE.md)。再分发时应按适用许可提供该构建对应的源码与完整许可，不得只用上游首页或最新版链接代替。

## Rclone

- **用途**：可选的 Google Drive 文件传输、备份与恢复。
- **安装包**：官方 Windows x64 NSIS 安装包使用 [Rclone v1.76.0 Windows amd64 官方归档](https://downloads.rclone.org/v1.76.0/rclone-v1.76.0-windows-amd64.zip)，安装到 `sidecar/rclone.exe`，其完整 MIT 许可同目录安装。单文件版或开发版可从 [Rclone 官方下载](https://rclone.org/downloads/) 自行获取，并将 `rclone.exe` 置于应用的 `sidecar/` 或加入 `PATH`。
- **许可与源码**：Rclone 采用 MIT 许可证，Copyright (C) 2012 by Nick Craig-Wood。见 [对应版本源码](https://github.com/rclone/rclone/tree/v1.76.0)、[上游许可原文](https://github.com/rclone/rclone/blob/v1.76.0/COPYING)及[仓库内完整许可文本](src-tauri/licenses/rclone-MIT.txt)。再分发时应保留相应版本的版权和许可声明。

## 构建依赖与平台组件

| 主要项目 | 许可证 |
|---|---|
| [Tauri v2](https://github.com/tauri-apps/tauri)（核心、JavaScript API 和 CLI） | 二选一：Apache-2.0 或 MIT |
| [React 与 React DOM](https://github.com/facebook/react) | MIT |
| [Vite](https://github.com/vitejs/vite) | MIT |
| [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss) | MIT |
| [TypeScript](https://github.com/microsoft/TypeScript) | Apache-2.0 |

直接和传递依赖的版本以 `src-tauri/Cargo.lock` 和 `package-lock.json` 为准，完整条款见各依赖包随附的许可文件。Windows、Microsoft Edge WebView2 Runtime 和可选的 Google Drive 服务按各提供方的条款使用，不适用 ClipEX 的 MIT 许可证。
