<!-- 职责：介绍 ClipEX 的功能、试用边界与构建方法。 -->
<!-- 输入：当前发布版本、应用功能与构建配置。 -->
<!-- 输出：试用提示、开发命令和许可入口。 -->
# ClipEX

**早期测试版（Early Alpha）· `v0.1.0-alpha.1` · Windows 11**

桌面端基于 **Rust + Tauri v2**，前端使用 React 和 TypeScript。

ClipEX 是面向剪辑师和个人创作者的免费开源本地素材管理器。把已有素材目录挂载进来，用缩略图、标签、备注、评分、主色或版权信息找素材，再把原文件拖进 Premiere Pro 等剪辑工具。不需要账号或联网即可使用本地功能；建立索引不会复制或移动原文件。

> **请先用素材副本试用。** 这是早期测试版，不建议直接用于唯一一份原件或生产素材库。挂载建立索引与主动整理不同：移动、重命名等操作会改动文件，同步也可能改动本地或远端内容。开启这些功能前，请另做一份独立备份，先在测试目录验证结果。

## 主要功能

- **本地索引与预览**：浏览目录和缩略图，筛选素材、记录版权与署名信息。视频和音频的部分预览能力需要外部工具 FFmpeg/FFprobe。
- **资源守护与托盘**：在剪辑软件运行或资源紧张时为前台应用让出资源。默认关闭主窗口时会销毁窗口并释放关联的 WebView2 控制器，而不是只隐藏窗口；Rust 后台与托盘继续运行。从托盘可以重建窗口，也可以选择「完全退出」停止后台。
- **本机 MCP**：内置 **15 项 MCP 工具**，涵盖检索、详情、重复候选、受控批量整理与撤销等。在「设置 → MCP 接入」手动启用；服务只监听本机回环地址，客户端须持有令牌，写权限默认关闭。只把「复制客户端配置」得到的内容交给受信任的客户端。
- **可选联网功能**：按需配置 AI 识图/听音服务或 Google Drive 备份。启用前请确认所选素材和发送目的地；Google Drive 功能需要另外安装 Rclone，并自行配置和授权 Google 桌面应用 OAuth。

## 从源码运行

需要 Windows 11、Rust stable（**1.90 或更新版本**，MSVC 工具链）、Visual Studio C++ Build Tools（含 Windows SDK）、Microsoft Edge WebView2 Runtime，以及支持依赖锁文件的 Node.js LTS（推荐 **24 LTS**，含 npm）。Windows 工具链安装可参考 [Tauri 前置条件](https://v2.tauri.app/start/prerequisites/#windows)。

在仓库根目录打开 PowerShell：

```powershell
npm ci
npm run tauri dev
```

`tauri dev` 会启动 Vite，并打开桌面窗口。只检查前端类型或构建前端，可分别执行 `npm run typecheck`、`npm run build`。在根目录运行 `npm run tauri build` 即可构建 Windows NSIS 安装包，默认输出至 `src-tauri/target/release/bundle/nsis/`；若指定了 Cargo 输出目录，则到相应目录查找。

检查和测试 Rust：

```powershell
Push-Location src-tauri
cargo check --locked
cargo test --locked
Pop-Location
```

运行完整的 Windows 集成测试前，请按下节安装外部工具。部分媒体测试需要支持 `libx264` 的 FFmpeg；真实 Rclone 测试请在同一 PowerShell 中设置 `$env:CLIPEX_TEST_RCLONE = (Get-Command rclone.exe -CommandType Application).Source`，再运行测试。不依赖外部工具的编译和本地基本功能可单独检查。

## 可选外部工具

本仓库与按上述配置构建的安装包不附带 FFmpeg、FFprobe 或 Rclone。请从 [FFmpeg 下载页](https://ffmpeg.org/download.html#build-windows)或 [Rclone 下载页](https://rclone.org/downloads/)获取所需的 Windows 构建，解压后把可执行文件所在目录加入 `PATH`，再重启终端和 ClipEX。可用 `ffmpeg -version`、`ffprobe -version` 和 `rclone version` 检查。FFmpeg 与 FFprobe 建议来自同一构建；不含 `libx264` 的构建无法执行依赖该编码器的实时转码回退。许可与对应源码说明见[第三方声明](THIRD_PARTY_NOTICES.md)。

## 许可

ClipEX 自有代码以 [MIT 许可证](LICENSE)发布。外部工具及其他依赖仍遵循各自的许可证。
