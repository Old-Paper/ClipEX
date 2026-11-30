<!-- 职责：说明 ClipEX 所调用外部工具的来源与许可。 -->
<!-- 输入：上游项目的下载入口与许可证。 -->
<!-- 输出：外部工具获取方法和再分发注意事项。 -->
# 第三方声明

ClipEX 自有代码采用 [MIT 许可证](LICENSE)。ClipEX 以独立子进程调用下列工具，不把它们链接到主程序。本仓库以及按仓库默认配置构建的安装包均不附带这三个可执行文件；需要相应功能时，请自行获取并安装。

## FFmpeg 与 FFprobe

- **用途**：媒体信息探测、缩略图和部分音视频预览。
- **获取**：[FFmpeg 上游下载页（Windows 构建）](https://ffmpeg.org/download.html#build-windows)提供构建来源。请从同一构建获取 `ffmpeg.exe` 和 `ffprobe.exe`，并将它们所在的目录加入 `PATH`。
- **许可**：FFmpeg 上游默认以 [LGPL 2.1 或更高版本](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html)许可；若启用 GPL 组件（如 `libx264`），则 FFmpeg 构建整体改按适用的 GPL 条款许可。启用 `--enable-nonfree` 的构建不可再分发。实际条款以所用二进制的构建选项和发行方声明为准。另见 [FFmpeg 官方许可说明](https://ffmpeg.org/legal.html)。
- **源码**：[FFmpeg 上游源码](https://ffmpeg.org/download.html#get-sources)。若再分发二进制，须按实际许可提供与该构建对应的源码（包括修改及相应构建脚本/配置），并附带适用的版权与许可文本；仅指向上游首页或最新版源码不能替代对应源码。

## Rclone

- **用途**：可选的 Google Drive 文件传输、备份与恢复。
- **获取**：[Rclone 官方下载](https://rclone.org/downloads/)。下载对应架构的 Windows 版本，将 `rclone.exe` 所在目录加入 `PATH`。
- **许可与源码**：Rclone 采用 MIT 许可证，Copyright (C) 2012 by Nick Craig-Wood。见 [上游源码](https://github.com/rclone/rclone)及[完整许可文本](https://github.com/rclone/rclone/blob/master/COPYING)。再分发时应保留相应版本的版权和许可声明。

## 构建依赖与平台组件

| 主要项目 | 许可证 |
|---|---|
| [Tauri v2](https://github.com/tauri-apps/tauri)（核心、JavaScript API 和 CLI） | 二选一：Apache-2.0 或 MIT |
| [React 与 React DOM](https://github.com/facebook/react) | MIT |
| [Vite](https://github.com/vitejs/vite) | MIT |
| [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss) | MIT |
| [TypeScript](https://github.com/microsoft/TypeScript) | Apache-2.0 |

直接和传递依赖的版本以 `src-tauri/Cargo.lock` 和 `package-lock.json` 为准，完整条款见各依赖包随附的许可文件。Windows、Microsoft Edge WebView2 Runtime 和可选的 Google Drive 服务按各提供方的条款使用，不适用 ClipEX 的 MIT 许可证。
