<!-- 职责：介绍 ClipEX 的功能、试用边界与构建方法。 -->
<!-- 输入：当前发布版本、应用功能与构建配置。 -->
<!-- 输出：试用提示、开发命令和许可入口。 -->
# ClipEX

**早期测试版本 · `v0.3.1` · Windows**

ClipEX 是面向剪辑师和个人创作者的免费开源本地素材管理器。  

我因为讨厌其他大部分素材管理软件需要登陆或者添加一大堆我根本用不到的功能，所以我使用AI制作了这个软件。  

> **请先用素材副本试用。** 挂载建立索引与主动整理不同：移动、重命名等操作会改动文件，同步也可能改动本地或远端内容。开启这些功能前，请另做一份独立备份，先在测试目录验证结果。

## 常见的误解：

1、ClipEX**可以识别你本地已经建好的文件夹**并显示里面的分层和对应素材，包括子文件夹也会在软件中分级显示。不会破坏你本地的文件夹！也无需你重新逐个导入一次。

2、导入素材到软件等于导入到对应的文件夹，反之同理。

3、这是一个开源软件，意味着你随时可以审查代码。目前的发布版也是由GITHUB自动构建的。不用害怕，大胆用吧！

## 主要功能：

- **本地索引与预览**：浏览目录和缩略图，筛选素材、记录版权与署名信息。视频和音频的部分预览能力由 FFmpeg/FFprobe 提供，官方 Windows x64 NSIS 安装包已随附这两个工具。
- **资源守护与托盘**：在剪辑软件运行或资源紧张时为前台应用让出资源。默认关闭主窗口时会销毁窗口并释放关联的 WebView2 控制器，而不是只隐藏窗口；Rust 后台与托盘继续运行。从托盘可以重建窗口，也可以选择「完全退出」停止后台。
- **本机 MCP**：内置 **17 项 MCP 工具**，涵盖检索、详情、重复候选、受控批量整理与撤销等。在「设置 → MCP 接入」手动启用；服务只监听本机回环地址，客户端须持有令牌，写权限默认关闭。只把「复制客户端配置」得到的内容交给受信任的客户端。
- **可选联网功能**：按需配置 AI 识图/听音服务或 Google Drive 备份。启用前请确认所选素材和发送目的地；官方 Windows x64 NSIS 安装包自带 Rclone，Google Drive 功能仍需自行配置和授权 Google 桌面应用 OAuth。

## 从源码运行

需要 Windows 11 或者 Windows 10（64 位，1803 及以上版本 / LTSC）、Rust stable（**1.90 或更新版本**，MSVC 工具链）、Visual Studio C++ Build Tools（含 Windows SDK）、Microsoft Edge WebView2 Runtime，以及支持依赖锁文件的 Node.js LTS（推荐 **24 LTS**，含 npm）。

Windows 工具链安装可参考 [Tauri 前置条件](https://v2.tauri.app/start/prerequisites/#windows)。

在仓库根目录打开 PowerShell：

```powershell
npm ci
npm run tauri dev
```

`tauri dev` 会启动 Vite，并打开桌面窗口。只检查前端类型或构建前端，可分别执行 `npm run typecheck`、`npm run build`。在根目录运行 `npm run tauri build` 即可构建 Windows NSIS 安装包，默认输出至 `src-tauri/target/release/bundle/nsis/`；若指定了 Cargo 输出目录，则到相应目录查找。这条命令产出的安装包不含内置媒体引擎与 Rclone，官方发布包按 [Windows 发布构建](docs/WINDOWS_RELEASE.md)复建。

检查和测试 Rust：

```powershell
Push-Location src-tauri
cargo check --locked
cargo test --locked
Pop-Location
```

运行完整的 Windows 集成测试前，请按下节安装外部工具。部分媒体测试需要支持 `libx264` 的 FFmpeg；真实 Rclone 测试请在同一 PowerShell 中设置 `$env:CLIPEX_TEST_RCLONE = (Get-Command rclone.exe -CommandType Application).Source`，再运行测试。不依赖外部工具的编译和本地基本功能可单独检查。

## 可选外部工具

官方 Windows x64 NSIS 安装包已内置 **Rclone v1.76.0**（MIT）与 **FFmpeg / FFprobe 8.1.4**（LGPL-2.1-or-later，随包附完整许可、构建配方与对应源码），装完即用，不需要另行配置 `PATH`。

单文件 `ClipEX.exe`、开发模式和 `npm run tauri build` 的普通构建不附带这些程序：可从 [FFmpeg 下载页](https://ffmpeg.org/download.html#build-windows)与 [Rclone 下载页](https://rclone.org/downloads/)获取 Windows 构建，解压后把可执行文件放进应用目录下的 `sidecar/`，或将其所在目录加入 `PATH`，再重启终端和 ClipEX；也可在「设置 → 媒体引擎（FFmpeg）」分别指定两个程序。内置构建不含 `libx264`，依赖该编码器的实时转码回退需要自备 FFmpeg。许可与对应源码说明见[第三方声明](THIRD_PARTY_NOTICES.md)。

## 许可

ClipEX 自有代码以 [MIT 许可证](LICENSE)发布。外部工具及其他依赖仍遵循各自的许可证。
