<!-- 职责：记录官方 Windows x64 NSIS 安装包的构建与核验步骤。 -->
<!-- 输入：干净源码、固定的 Rclone 与 FFmpeg 构建输入及对应源码。 -->
<!-- 输出：可复验的安装包、侧车许可清单和发货前检查项。 -->
# Windows x64 NSIS 发布构建

在仓库根目录打开 PowerShell。需要 Node.js、Rust MSVC x64 工具链、Windows `tar.exe`（支持 Zstandard）、`curl.exe` 和 7-Zip。逐条成功后继续：

```powershell
npm ci
./scripts/stage-release-rclone.ps1
powershell.exe -NoProfile -File ./scripts/media-build/rebuild-runtime.ps1
# 将上一步输出的 Result: 路径填入参数，不要替换为系统 PATH 上的 FFmpeg
./scripts/stage-release-media.ps1 -RuntimeDirectory '<Result 路径>'
./scripts/assert-release-sidecars.ps1
./scripts/build-windows-release.ps1
```

有审核过的本地输入缓存时，两个媒体脚本均可传 `-Cache <目录>`；固定 SHA-256 仍生效。重复暂存只接受完全一致的目标内容；版本变更时须先把旧的 **发布暂存** 移走，再建新目录，勿误用应用安装目录或任何素材库。`src-tauri/release-sidecar/` 和临时编译目录均不提交。安装包路径通常在 `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`，配置了 `CARGO_TARGET_DIR` 时以该路径为准。

发布构建在前端构建前重验所有固定字节、安装映射和两程序的构建参数。成品检查必须再做一次：

```powershell
./scripts/assert-nsis-rclone.ps1 -Installer '<实际生成的 setup.exe>'
Get-FileHash -Algorithm SHA256 -LiteralPath '<实际生成的 setup.exe>'
```

成品门禁用 7-Zip 列出精确路径，只提取固定的侧车文件到随机临时目录；先验证哈希，再以仅系统目录的 PATH 运行 `ffmpeg -buildconf` 和 `ffprobe -buildconf`。旧脚本名保留作兼容入口，已同时核对 Rclone 和媒体侧车。它不运行安装器，也不替代隔离桌面、升级、覆盖、卸载测试。

## 固定载荷与许可

- `sidecar/rclone.exe` 与 `sidecar/rclone-MIT.txt`：来自 [Rclone v1.76.0 Windows amd64](https://downloads.rclone.org/v1.76.0/rclone-v1.76.0-windows-amd64.zip) 与完整 MIT 许可；升级时核对 [SHA256SUMS](https://downloads.rclone.org/v1.76.0/SHA256SUMS)。
- `sidecar/media-lgpl/`：FFmpeg / FFprobe 8.1.4 独立进程、带版本名的 FFmpeg DLL、六个依赖 DLL、完整许可/专利声明、构建说明与七个对应源码归档。文件名与 SHA-256 以 [`media-sidecar.lock.json`](../src-tauri/media-sidecar.lock.json) 为准；JSON 按格式不插入注释。无 FFplay、无 PATH 依赖、无 GPL/nonfree/version3 组件。FFmpeg 和依赖使用共享 DLL；ClipEX 不加载 FFmpeg SDK。
- 配方和精确二进制输入见 [`scripts/media-build/`](../scripts/media-build/)；`BUILD-CONFIG.txt` 与安装程序实际输出逐旗标比对。`ffmpeg-ametadata-avformat.patch` 为共享 `avfilter` 显式添加 `avformat` 链接；不改许可证或媒体算法。`THIRD_PARTY_NOTICES.md` 解释许可证、替换与再调试权利；上游长许可证按锁从原档原字节抽出，不截断，也不作为超 300 行维护文本提交。
- 普通开发模式、`cargo check` / `cargo test` 和单文件 `ClipEX.exe` 不打包这些载荷；不能用单文件版代替 NSIS 首装验收。单文件版可用应用内媒体引擎设置选择兼容的两个程序；Rclone 可在 `sidecar/` 或 PATH 单独提供。Google Drive 授权由用户完成。

## 发货及后续版本 checklist

1. 从上游独立核对版本、签名/哈希、MSYS2 对应包版本和所有运行时许可证。配方、实际 `-buildconf`、DLL 导入闭包、解码/编码/滤镜、源码（含修改和构建脚本）与安装映射必须一起审；不能从现有 PATH 复制任意程序再反算哈希。
2. 保留本版安装包哈希、实际对应源码和本次配方的不可变副本。从七个安装内源码归档、两份锁及配方生成同版本的源镜像清单，记录发布地址、字节数、SHA-256、负责人及保留周期。另将构建输入锁中的工具链和依赖归档完整保存在维护者的构建缓存，不依赖会删旧包的滚动仓库；这些构建输入不另装到用户机器。镜像发布与下载复验是维护者的发货事项，不代表本地打包已对外发布。
3. 核对普通构建不依赖任何 release 暂存，暂存/解包门禁分别拒绝缺失、额外或被篡改的文件。带真实已校验的媒体侧车，按 [`media-desktop-smoke.mjs`](../scripts/media-desktop-smoke.mjs) 和 [`smoke-nsis-upgrade.ps1`](../scripts/smoke-nsis-upgrade.ps1) 执行隔离桌面及升级验证；不能用 `-buildconf` 成功替代视频与音频行为测试。
4. 维护者保存签名结果或明确未签名、安装包哈希和回归证据。任何远端发布、源镜像上传或真实 Drive/库试跑都不属于上面的本机构建命令。
