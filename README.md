<!-- 职责：介绍 ClipEX 的功能、试用边界与构建方法。 -->
<!-- 输入：当前发布版本、应用功能与构建配置。 -->
<!-- 输出：试用提示、开发命令和许可入口。 -->
# ClipEX

**早期测试版（Early Alpha）· `v0.1.0-alpha.4` · Windows 11**

桌面端基于 **Rust + Tauri v2**，前端使用 React 和 TypeScript。

ClipEX 是面向剪辑师和个人创作者的免费开源本地素材管理器。把已有素材目录挂载进来，用缩略图、标签、备注、评分、主色或版权信息找素材，再把原文件拖进 Premiere Pro 等剪辑工具。不需要账号或联网即可使用本地功能；建立索引不会复制或移动原文件。

> **请先用素材副本试用。** 这是早期测试版，不建议直接用于唯一一份原件或生产素材库。挂载建立索引与主动整理不同：移动、重命名等操作会改动文件，同步也可能改动本地或远端内容。开启这些功能前，请另做一份独立备份，先在测试目录验证结果。

## 主要功能

- **本地索引与预览**：浏览目录和缩略图，筛选素材、记录版权与署名信息。视频和音频的部分预览能力由 FFmpeg/FFprobe 提供，官方 Windows x64 NSIS 安装包已随附这两个工具。
- **资源守护与托盘**：在剪辑软件运行或资源紧张时为前台应用让出资源。默认关闭主窗口时会销毁窗口并释放关联的 WebView2 控制器，而不是只隐藏窗口；Rust 后台与托盘继续运行。从托盘可以重建窗口，也可以选择「完全退出」停止后台。
- **本机 MCP**：内置 **15 项 MCP 工具**，涵盖检索、详情、重复候选、受控批量整理与撤销等。在「设置 → MCP 接入」手动启用；服务只监听本机回环地址，客户端须持有令牌，写权限默认关闭。只把「复制客户端配置」得到的内容交给受信任的客户端。
- **可选联网功能**：按需配置 AI 识图/听音服务或 Google Drive 备份。启用前请确认所选素材和发送目的地；官方 Windows x64 NSIS 安装包自带 Rclone，Google Drive 功能仍需自行配置和授权 Google 桌面应用 OAuth。

## 从源码运行

需要 Windows 11、Rust stable（**1.90 或更新版本**，MSVC 工具链）、Visual Studio C++ Build Tools（含 Windows SDK）、Microsoft Edge WebView2 Runtime，以及支持依赖锁文件的 Node.js LTS（推荐 **24 LTS**，含 npm）。Windows 工具链安装可参考 [Tauri 前置条件](https://v2.tauri.app/start/prerequisites/#windows)。

在仓库根目录打开 PowerShell：

```powershell
npm ci
npm run tauri dev
```

`tauri dev` 会启动 Vite，并打开桌面窗口。只检查前端类型或构建前端，可分别执行 `npm run typecheck`、`npm run build`。

构建附带 Rclone 与 FFmpeg/FFprobe 的 Windows x64 NSIS 安装包，请按 [Windows 发布构建](docs/WINDOWS_RELEASE.md)复建并暂存固定的 LGPL 媒体侧车，再通过 `./scripts/build-windows-release.ps1` 构建和校验。默认输出至 `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`；若设置了 `CARGO_TARGET_DIR`，则到相应目录查找。普通开发与 Rust 检查不需要发布暂存。

检查和测试 Rust：

```powershell
Push-Location src-tauri
cargo check --locked
cargo test --locked
Pop-Location
```

运行完整的 Windows 集成测试前，请按下节准备外部工具。部分媒体测试生成测试样本时需要带 `libx264` 等编码器的 FFmpeg，请为这些测试使用单独的构建（此依赖不随安装包分发），并把测试工具目录加入当前 PowerShell 的 `PATH`。真实 Rclone 测试请在同一 PowerShell 中设置 `$env:CLIPEX_TEST_RCLONE = (Get-Command rclone.exe -CommandType Application).Source`，再运行测试。不依赖外部工具的编译和本地基本功能可单独检查。

## 可选外部工具

仓库不提交第三方可执行文件。官方 Windows x64 NSIS 安装包内置 Rclone；单文件 `ClipEX.exe` 和开发模式不附带 Rclone，可从 [Rclone 下载页](https://rclone.org/downloads/)获取 Windows 构建，解压后将 `rclone.exe` 放进应用目录下的 `sidecar/`，或将其所在目录加入 `PATH`。

官方 Windows x64 NSIS 安装包在 `sidecar/media-lgpl/` 内置 FFmpeg 与 FFprobe 8.1.4（LGPL），无需配置系统 `PATH`。单文件 `ClipEX.exe` 和开发模式不附带这两个工具；可从 [FFmpeg 下载页](https://ffmpeg.org/download.html#build-windows)获取同一 Windows 构建中的两个程序，在「设置 → 媒体引擎（FFmpeg）」分别指定路径，或将其所在目录加入 `PATH` 后重启终端和 ClipEX。随附构建不包含 `libx264`。许可与对应源码说明见[第三方声明](THIRD_PARTY_NOTICES.md)。

## 许可

ClipEX 自有代码以 [MIT 许可证](LICENSE)发布。外部工具及其他依赖仍遵循各自的许可证。
