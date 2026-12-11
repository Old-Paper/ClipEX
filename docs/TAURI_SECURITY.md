<!-- 职责：说明 Tauri v2 安全配置、IPC 权限、资产协议安全域与 JSON 格式例外。 -->
<!-- 输入：src-tauri/tauri.conf.json、capabilities/default.json、build.rs 应用清单、asset_scope.rs。 -->
<!-- 输出：放行新命令、扩展资产协议安全域时必须遵循的步骤与已知边界。 -->
# Tauri v2 安全配置说明

## IPC 权限（最小必要）

- `build.rs` 用 `tauri_build::AppManifest::commands` 登记应用命令，tauri-build 自动生成 `allow-<命令>` / `deny-<命令>` 权限。登记后，未写入 capability 的命令一律被拒。
- `capabilities/default.json` 只授予 `main` 窗口应用命令，且命令清单以 `src-tauri/src/lib.rs` 的 `generate_handler!` 注册表为唯一事实来源：`build.rs` 从同一注册表生成权限，`capabilities/default.json` 逐条授予。三者必须保持一致，本文不维护手写命令总数——增删命令后以三处清单的集合比对为准。最早的 12 个为 `health-check`、`list-roots`、`add-root`、`scan-root`、`list-asset-cards`、`list-folders`、`get-preview-path`、`resolve-asset-path`、`runtime-paths`、`pick-root-folder`、`open-asset-external`、`start-asset-drag`。
- STEP 06 引入详情、备注、评分、标签与主色回填；阶段 C 已撤销独立的旧评分/标签写命令，界面写入走 `edit_assets_recorded`，重放走 `replay_asset_edits`。STEP 06 当时未授予 `core:*` 或插件权限。新增命令须同步 build 清单、capability、Rust handler 与前端 IPC 封装，并在审核包登记。
- `get_asset_detail` 返回最后索引路径，仅用于显示，不授予文件访问权；预览、打开和拖拽继续走既有路径校验。元数据写入使用本机 `device_id`，不接受前端传入的身份。`backfill_missing_colors` 只读按素材 UUID 导出的私有 WebP 缓存路径，不接收任意路径，不改变资产协议安全域。
- `list_folders` 只读枚举已挂载根内的可见目录，合并索引位置计数后仅返回相对路径、计数、时间与排序结果；卡片目录筛选仍用绑定参数查询，不用筛选值直接访问文件系统。`get_preview_path` 只接收 UUID，沿用已挂载根与原文件校验，只返回可尝试内置预览的路径或 `null`，不扩大资产协议安全域。
- STEP 08 只新增 `allow-get-settings`、`allow-update-settings`、`allow-get-guard-status`。设置更新只接受性能与避让字段；已有同步配置和未知字段由后端保留，不能用该命令写入。`config.json` 继续受静态 deny 保护。没有增加 `core:event`、托盘控制 IPC、shell 权限或前端文件权限。
- 资源状态由存活窗口每 2 秒轮询；窗口销毁后不再轮询。托盘仅由 Rust 处理，重建使用原 `main` 窗口配置与同一 capability，未放宽 CSP 或资产安全域。Windows Job 只纳管 FFmpeg/FFprobe 子树，不纳管 ClipEX 或 WebView2；它只约束子进程归属和回收，不设杀进程的内存上限。
- STEP 08 Release 冒烟实测三个新增 IPC 在 `main` 可用，剪辑命中后扫描和补提均被 `guard_paused` 拒绝；关窗销毁后所属 WebView2 进程数归零。托盘唤醒后的同权限复验未完成，见本阶段审核包。
- STEP 09 仅授予 `main`：`allow-get-sync-config`、`allow-update-sync-config`、`allow-get-sync-status`、`allow-start-google-oauth`、`allow-cancel-google-oauth`、`allow-disconnect-google-account`、`allow-trigger-sync`、`allow-cancel-sync`、`allow-list-sync-conflicts`。不授予 shell、HTTP、额外文件系统或事件插件权限。OAuth 客户端密钥是专用更新请求的只写字段；普通设置、同步状态和冲突摘要不回传密钥或 Token。
- Google 登录由后端在 `127.0.0.1` 临时端口处理，使用一次性随机 `state` 与 S256 PKCE；系统浏览器仅打开经检查的 `https://accounts.google.com/` 地址。DPAPI 以当前 Windows 用户身份保护凭据；Rclone 临时配置采用原生加密格式，密码仅在子进程环境中传入；日志和输出不经 IPC 返回。
- 不使用 v1 的 `allowlist`。`withGlobalTauri=false`，前端只通过 `@tauri-apps/api` 的 `invoke`。

## 文件夹与库内回收站（STEP 10-P2-A）

- 仅 `main` 新增 `allow-create-folder`、`allow-rename-folder`、`allow-move-folder`、`allow-reorder-folder`、`allow-reveal-folder`、`allow-trash-folder`、`allow-trash-assets`、`allow-list-trash`、`allow-restore-trash`、`allow-delete-trash`、`allow-clear-trash`。返回类型由后端导出；不增加 shell、通用文件系统或事件发送权限。
- 目录 IPC 以已挂载根 ID 和库内相对路径定位，素材删除只接收素材 ID，回收站操作使用已挂载根 ID 与回收站条目 ID。拒绝根目录破坏、目录自嵌套、越界、保留名称和重解析点。资源管理器入口只打开已校验的目录。重命名、移动与软删除在编辑器避让命中时拒绝；排序只写私有 `folder_order.json`，不改原件。
- `.clipex_trash` 在库根内、同盘移动，不进正常索引。还原冲突自动顺延且不覆盖；彻底删除和清空需 UI 确认和专用 IPC 的确认参数。确认是防误操作，不是独立身份授权。资产协议新增 `**/.clipex_trash`、`**/.clipex_trash/**` 拒绝项，私有排序 JSON 继续受原有静态规则保护。
- 原生拖入仍核销同一真实 Drop 授权；侧栏目标行优先于右侧当前打开文件夹。前端命中不授予权限，后端仍检查实际挂载、祖先和目标目录；当前空目录也适用。

## 历史整理信息与同步进度

- 旧的手动预览和导入 IPC 及其权限已移除。完整扫描后，后端仅在当前挂载根内定位历史数据源；源库与 WAL/SHM 只复制到 UUID 隔离目录，SQLite 以只读方式打开副本，随后清理副本。默认保留手写备注和已有评分、合并标签，不提取版权信息。成功标记与目录排序保存在本地 `folder_order.json`；仅首次成功向 `main` 派发 `historical-metadata-imported`（无载荷），失败只写本地日志。
- 导入不扩大 CSP、资产协议或其他窗口权限；不授予通用文件系统、Shell、HTTP 或前端发送事件权限。`sync-progress` 复用 `main` 已有的监听/取消监听权限，仅由后端发往 `main`，只含阶段、百分比、字节/文件计数和库序号；完成、取消或失败用 `null` 清除。
- 不向前端传输 Rclone 原始日志，不按日志中的任意路径执行操作。测试不读取用户凭据或真实素材库。

## OLE 拖出（STEP 05）

- `start_asset_drag` 只接收 1~200 个素材 UUID，前端不能传路径。后端逐个复用 `resolve_asset_path` 的在线、根漂移、私有目录重叠与逐级重解析点校验，剥离 `\\?\` / `\\?\UNC\` 后再次规范化比对，不一致即拒绝。
- 只提供 `CF_HDROP` 且只允许 `DROPEFFECT_COPY`，目标无法移动或删除原件；不写数据库，不复制原件。
- UIPI：ClipEX 以管理员运行时无法拖入普通权限程序（反之亦然）。返回值带 `elevated`，前端提示用户以相同权限运行；不提供提权或降权绕过。

## 外部拖入（STEP 10-P1）

- `main` 开启并使用 Tauri 原生 Webview 拖放。capability 只新增 `allow-import-dropped-paths`、`core:event:allow-listen` 和 `core:event:allow-unlisten`，不授予事件发送、通配权限或前端文件系统权。Rust 只核销与 `main` 最近一次原生 Drop 完全匹配的路径列表：10 秒内一次有效，无原生事件的合成 IPC 拒绝；ClipEX 自身 OLE 拖出会话不签发该授权。
- 单独拖入目录（无目标或挂载根行）沿用现有挂载校验，不复制原件。指定已挂载根或其子目录时可复制文件；目录只在子目录目标递归复制。非法路径、私有目录重叠、重解析点与复制到自身子树会被拒绝；源和目标相同则跳过。Windows 拒绝 ADS / 保留名称并在复制时持有不共享删除的路径句柄。文件仅以原子 `create_new` 创建，顶层重名另起名称，不覆盖现存文件；不移动源。完成后复扫受影响的根，守护拒绝或扫描不完整时只报告警告。
- 递归导入不是快照：每个子目录在实际读取或写入前重新检查全部祖先、路径类型及规范包含关系，复制时持有相应 Windows 路径句柄。并发修改仍可能改变尚未打开的普通子目录内容。Windows 复制中断只尝试对本次创建的输出句柄标记删除，不在关闭句柄后按路径删除；清理失败会提示用户。
- Tauri 2.12.7 的顶级 WebviewWindow 原生 Drop 走 WindowEvent；框架会先自动把原生交付的文件或目录树（递归）加入资产协议 scope，再通知 JS 和应用的 Rust 窗口事件监听器。应用不主动放行额外源路径；已有静态 deny 仍优先，此限制不能用取消订阅或拒绝 import IPC 撤销，亦不应通过永久 deny 误伤后来合法挂载的路径。此次未修改 CSP 或静态资产协议规则。

### 为何不授予 `dialog:allow-open`

`tauri-plugin-dialog` 2.8.4 的 JS `open` 命令在用户选中目录后会调用 `asset_protocol_scope().allow_directory(path, directory)`，即把任意选中目录递归加入资产协议安全域。这会绕过 `add_root` 的私有目录重叠与重解析点校验。因此：

1. 插件仅在 Rust 侧初始化（`tauri_plugin_dialog::init()`），供 `pick_root_folder` 命令在 `spawn_blocking` 中调用 `blocking_pick_folder`，只返回路径字符串，不改安全域。
2. capability 不含任何 `dialog:*` 权限。WebView2 冒烟实测 `plugin:dialog|open` 被拒（`dialog.open not allowed`）。
3. 选中路径仍须经 `add_root` 校验入库后，才由 `asset_scope::allow_root` 放行。

### 为何不授予 `dialog:allow-message`（回收确认必须用应用内模态）

`tauri-plugin-dialog` 2.8.4 的 `init()` 在 Windows 上通过 `builder.js_init_script(include_str!("init-iife.js"))` 注入脚本，**全局覆写 `window.confirm` 与 `window.alert`**：

```js
window.alert = function (e) { n("plugin:dialog|message", { message: e.toString() }) };
window.confirm = async function (e) { return "Ok" === await n("plugin:dialog|message", { message: e.toString(), buttons: "OkCancel" }) };
```

即原生同步 `confirm()` 变成异步函数并改走 `plugin:dialog|message` IPC。本应用的 capability 不含任何 `dialog:*` 权限，该命令被 ACL 拒绝（`Command plugin:dialog|message not allowed by ACL`），返回的是 rejected Promise 而非 `false`，因此任何 `await window.confirm(...)` 的确认分支都永远不成立。2026-11-30 引入回收确认后，「移入回收站」在右键菜单、Delete 键与侧栏文件夹三处同时失效，直到 2026-12-03 改回应用内确认。

因此：**不得使用 `window.confirm` / `window.alert` / `window.prompt`**。回收确认统一走 `src/lib/trashPrompt.ts` 的可等待存储与 `src/components/TrashConfirm.tsx` 的原生 `<dialog>` + `showModal()`；其他确认沿用 `TrashView`、`SyncTrashGuardModal`、`WorkspaceTabBar` 的同一 `<dialog>` 范式。授予 `dialog:allow-message` 只是把弹窗实现交给插件，既扩大了 IPC 面又不解决同步语义，故不采纳。

## 回环视频服务（STEP 11-A）

- 仅 `main` 的 `begin_video_preview` / `cancel_video_preview` IPC 可签发或撤销会话。协商只接收 UUID、模式、时间及代数。后端从 SQLite 解析已挂载在线视频，复用根漂移、私有目录重叠和逐级重解析点校验；HTTP 不接收本地路径，读代理或启动转码前再次复核当前代数与源文件。
- 服务仅监听 `127.0.0.1:0`，会话 URL 含每次启动随机生成的 256-bit 令牌；令牌仅驻内存，不写日志和索引。缓存位于本地应用数据 `cache/media_preview/`，不加入 `assetProtocol` 安全域；原生直通沿用已挂载原件的资产协议。原文件校验与 FFmpeg 按路径打开不是同一原子操作。
- 只对 `media-src` 放行 `http://127.0.0.1:*`；不放开脚本、网络请求、其他来源或任意路径 IPC。关闭窗体和更换代数时注销旧流；Windows Job Object 关闭会终止子树。
- Release 冒烟需明确传 `--isolated-media-smoke`。启动拒绝无效临时根和不匹配的 WebView2 用户目录，只对本次临时缩略图目录加运行时放行。普通启动保持原有数据目录和 WebView2 配置。

## 专业静帧回环代理（STEP 11-B）

- 仅 `main` 获准调用 `prepare_still_preview(asset_id)`；仅接受规范 UUID。按 SQLite 在线位置复用根、路径与重解析点检查，返回认证 URL，不接受或回传原件路径。仅明确打开 QuickLook 时生成 2048px 档。
- `/still-thumb` 与 `/still-display` 复用本次启动的 256-bit 回环令牌；核对 Host、令牌及 UUID，不支持浏览器跨源读取权限。缩略图通过 SQLite 卡片与私有缓存命中，不读素材原件；高清交付再验在线位置与文件戳。两档均检查 WebP 头，不扩大资产协议安全域。
- 子进程以 `CREATE_NO_WINDOW` 进入既有 Job，独立于视频槽；取消或 15 秒超时将回收子进程。进程内先检查文件、尺寸及估算展开预算，再解码，仅写应用数据内的暂存 WebP。Job 用于进程归属与回收，不是权限沙箱，也未设置操作系统级进程内存限额。
- 新增 CSP 仅在 `img-src` 放行 `http://127.0.0.1:*`；`connect-src`、`script-src`、IPC 权限模型与 assetProtocol 不扩张。

## 专业媒体规格与试听（STEP 12-A）

- 仅 `main` 新增 `get_asset_media_specs(asset_id)` 和 `reveal_asset(asset_id)`；两者检查窗口标签与规范 UUID，复用 SQLite 在线位置、挂载根及逐级路径检查。规格无原件路径返回；定位用 Windows Shell 的文件选择 API 打开所在目录，不执行原件，不传命令行或用户输入路径。
- 选择详情／试听时才读取规格；独立索引仅写应用私有 `cache/media_preview/`，不变更主库结构或资产协议许可。图片只读有界头部；音视频识别和 EBU R128 仅允许本地文件输入，沿用无窗口 Job 与硬超时；探测不写原件。
- 经令牌、会话及素材校验的 `/media` 响应仅对 `http://tauri.localhost`、`https://tauri.localhost` 和调试构建的 `http://localhost:1420` 返回对应固定 `Access-Control-Allow-Origin` 与 `Vary: Origin`；不反射外部来源，不带凭据，不放行静帧或新增通用跨域入口。原生直通使用 Tauri 资产协议原有基于窗口来源的 CORS。
- Web Audio 只接入实际通过匿名 CORS 成功载入的受控来源；失败保留原生播放和可安全实现的音量衰减。未扩大 `media-src`、`connect-src`、静态资源目录或前端插件权限；响度与音量设置只存本地。

## 版权与来源（STEP 12-B）

- 仅 `main` 获准调用 `get_asset_rights(asset_id)`、`save_asset_rights(request)`、`open_asset_source_url(asset_id)`。写入校验素材 UUID、字段长度及证书 UTF-8 字节数；时间、证书存档时间和设备 UUID 由后端确定，不接受前端指定。
- `.txt` 文件只通过浏览器标准 `<input type="file">` 用户选择，不向 Rust 传路径，也不授予 `dialog`、文件系统、剪贴板插件、Shell 或通用 URL 打开权限。前端拒绝超过 256 KiB 或 UTF-8 解码失败的文件，后端独立重验字节上限；证书作为纯文本存储、显示、复制。
- 打开来源只按素材 UUID 从 SQLite 查已保存的链接，再检查非空主机、`http://` 或 `https://`、长度、凭据、控制字符、空白与点段跳转（含百分号编码），复用现有 `ShellExecuteW` 通道且不传命令行参数。不会预取 URL；只有用户主动操作才交给系统浏览器。未扩大 CSP 或资产协议安全域。

## 独立素材库（STEP 12-C）

- 复用仅 `main` 的 `allow-list-tags`。`rootId` 可省略或为 `null`（全库）；传根 ID 时仅限制在线素材计数，不限制全局标签字典，不把入参当作本地路径。
- 仅 `main` 新增 `allow-remove-root`，只接受已挂载根 ID。界面先以中文确认；后端仅移除挂载与位置索引并撤销该根的资产协议授权，不删除本地文件、不清空回收站、不删除素材元数据或全局标签。STEP 12-C 的素材网预留区不创建 WebView、不请求网络；CSP 和网络权限不变。STEP 12-D 的独立视图见下节。

## 原生素材网（STEP 12-D）

- 浏览器 v2 为网页标签按需建立独立子宿主，用 Tauri `WebviewBuilder` 挂载 WebView2；起始页不建子视图。正文按主窗实测边界布局，设置面板等待隐藏确认、抽屉等待收窄确认。`portal_*` 命令只授予本地 `main` WebView，命令层另验调用身份；远端页没有主窗 capability。
- 独立 Profile 为 `<app_local_data_dir>/portal_webview/`，加入资产协议拒绝清单；不共享主窗口 Profile 或 Drive OAuth，不修改 UA。普通站点入口要求 HTTPS；YouTube Audio Library 只能经固定 HTTPS 地址交给 ShellExecuteW，网页不能调用该通道。主窗口 CSP 无变更。
- 页面元数据通过原生 `ExecuteScript` 单次读取 DOM/URL，不提供通用网页 Rust IPC。元数据与下载文件名均不可信；预设主机、URL、许可链接、扩展名、文件名、证书字节数和唯一 ID 由后端复核。授权状态是归档建议，不代表站点的所有素材可商用。
- 媒体探针使用原生 WebView2 消息，不开放 Tauri 的远程 capability。按标签、控制器代次与已提交文档核对令牌、挑战和页面轮次。宿主下行消息由当前控制器私钥签名；探针按序验签后才解释回执，不以 WebView2 消息的 `isTrusted` 标志鉴别宿主。保存仍须核销独立的原生输入。MyInstants 只允许同源 HTTPS 443 的 `/media/sounds/*.mp3`；Pinterest 快存须验证站点与媒体候选。下载逐跳解析并钉住经验证的公网地址；不能证明最终连接地址的上游代理不予使用。页面快存只接受当前前台子视图在文档握手后产生的短时、一次性原生输入；普通回环 Mock 不开放。候选版须经同哈希隔离点击验收才能发布。不会转发浏览器 Cookie 或凭据。
- `DownloadStarting` 在浏览器创建目标文件前转向 `%TEMP%/clipex_portal_stage/<session>/<uuid>.part`。下载前发生的跨子域/CDN 重定向交接与受控站点的子帧下载导航仅在广告/追踪域名拦截与 HTTPS URL 校验通过后放行，不扩大主窗 CSP、远程 capability 或任意本地路径写入权。归档端依据已挂载的在线根和相对目录定位，使用钉住的目录句柄与防覆盖发布，落盘后才索引。Pixabay 证书只写入版权记录或暂存内存，不写入素材库目录。
- 只有已有的隔离启动校验通过，且设置 `CLIPEX_PORTAL_SMOKE_URL` 时才允许指定 `http://127.0.0.1:<port>/…`；双站点验也必须通过隔离模式校验：一次性标记、指定的两个 HTTPS 页面及合成媒体均来自本地固定响应，未知资源不转发，下载目的地限定为临时库的 Saved 目录。主/子 CDP 端口只用于隔离点验。测试使用临时应用数据、Profile 和挂载根，不访问站点实网或真实用户目录。
- 普通网页首航前检查 WebView2 实际代理参数；HTTPS 隧道只接受通过整组公网地址校验的连接目标。该限制作用于受控子视图，不是系统防火墙；站点改版或第三方 CSP 可能使语义样式失效，不影响独立的请求过滤。STEP 12-D-HOTFIX 将浏览器策略与 STEP 12-B 的版权校验分离：浏览器 v2 接受合法百分号编码和最长 4,096 字节的 HTTPS URL，广告/追踪域名仍拦截。归档仍不写入未通过版权校验的 URL，例如 FreePD 的编码空格曲目路径或超长页面 URL。
- 浏览器只向主窗口报告阶段、HRESULT / WebErrorStatus 和固定中文说明，不拼入浏览器错误文本、URL 或本地 Profile 路径。仅在已校验的隔离 Mock/CDP 会话下，临时数据目录中的 `portal-guard-active` 标记可模拟命中；普通启动不读取这个标记。

## 素材网归档与未分类整理（STEP 12-E）

- 仅 `main` 获准调用 `portal_inbox_counts`、`portal_directory_memory`、`portal_clear_directory_memory`；命令层再核对 WebView 和窗口标签。未分类移动使用 `move_assets_recorded` 的 `inboxOnly` 模式，撤销与重做使用 `replay_asset_moves`。目录记忆以已挂载根 UUID 和五类枚举为键，路径由后端验证；旧版按音频合并的目录值不自动继承到音效和音乐。计数接口仅返回挂载根 ID 和在线数量，不创建目录。
- 未选有效目标且无该类记忆时，归档在钉住的库根内按需创建固定的真实目录 `未分类`。拖放请求不含源路径，最多接受 200 个素材 UUID，仅移动当前根 `未分类` 直属在线条目。源与目标目录链都拒绝重解析点；使用既有不覆盖同卷重命名，SQLite 事务只更新位置，失败时尽力逆序撤销磁盘更改。对多文件不承诺跨磁盘与数据库的崩溃原子性；不增加文件系统、Shell 或网页 IPC 权限。
- 守护降载不拦截用户发起的归档；暂存、文件发布、索引、标签和版权仍遵循独立的路径、资源与事务校验。移动与其他磁盘整理操作沿用原守护门闸。缩略图与主色不在必须完成的归档事务内。
- 自动证书探测仅发生于当前受控 Pixabay 页面和对应媒体下载后。没有公开 URL 的识别按钮最多点击一次，仍走原生下载；若控件声明了可核对的当前素材证书 URL，则在当前文档中同源 GET 一次，禁止重定向，从脚本结果仅取最多 256 KiB 的证书字节；不读取、导出浏览器凭据或增开连续下载权限。原生侧再次验证文档、素材与证书，才提交既有归档队列。网页作者、标签和证书始终视为不可信数据；版权 URL 校验、主窗 CSP、广告规则和子视图零 Tauri IPC 均不变。

## CSP

```
default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: asset: http://asset.localhost http://127.0.0.1:*; media-src 'self' blob: asset: http://asset.localhost http://127.0.0.1:*; connect-src ipc: http://ipc.localhost
```

相对 STEP 03 只在 `img-src`、`media-src` 追加 `asset:` 与 `http://asset.localhost`。禁止远程脚本与远程资源，冒烟中远程图片被 CSP 拒绝。`style-src 'unsafe-inline'` 供 Vite 与运行时内联样式（瀑布流定位），阶段 2 评估收紧。Tauri 以响应头注入 CSP，页面内无 `<meta>`。

## assetProtocol（已启用，STEP 04）

- `Cargo.toml` 的 `tauri` 开启 `protocol-asset` 特性，`app.security.assetProtocol.enable=true`，两者须一致（tauri-build 核对）。
- 静态 `scope.allow` 仅 `["$APPLOCALDATA/thumbs/**"]`（缩略图缓存根），禁止 `**` 或整盘通配。
- 静态 `scope.deny`：`$APPLOCALDATA/*.db`、`*.db-wal`、`*.db-shm`、`*.db-journal`、`device_id`、`*.json`、`EBWebView/**`、`$APPLOCALDATA/portal_webview/**`、`$APPLOCALDATA/sync/**`、`$APPLOCALDATA/*.conf`。Tauri 先判 deny，deny 优先于运行时放行。
- 运行时放行（`src-tauri/src/asset_scope.rs`）：
  1. 启动 `bootstrap::restore_asset_scope` 读取 `mounted_roots()`，对每个根执行 `current_root`（规范化、拒绝重解析点、拒绝漂移）与 `reject_private_overlap`（拒绝与应用数据目录互相包含），通过后 `allow_directory(root, true)`；离线、漂移或非法根跳过并写 stderr。
  2. `add_root` 入库成功后立即以同一校验放行；`scan_root` 成功后尽力重放行，使启动时离线的盘重新上线可预览。
  3. 安全域只存内存，每次启动重建，不持久化。
- Tauri `is_allowed` 会对请求路径解析符号链接并规范化后再匹配，指向根外的联接点按真实位置判定，不在根内即拒绝。冒烟实测 `library.db`、`device_id`、根外文件均返回 403，挂载原件与缩略图返回 200，MP4 走 206 Range。
- 离线根不签发 URL：`resolve_asset_path` 对离线或文件缺失返回错误，前端不拼接路径。

### 已知边界

- 显式卸载已挂载库时，拒绝该根及记录的同一路径写法；Tauri 的运行时拒绝规则优先于放行，且本进程内不可撤回，因此重新挂载相同或重叠路径须完全退出并重启。回收站非空或不可验证、目录离线或异常、或仍被选为备份源时，卸载拒绝执行；不会为卸载自动清空回收站或改写同步设置。
- 校验与协议读取之间不是原子操作；协议对每次请求重新规范化，可缓解但不能完全排除并发替换目录。
- `open_asset_external` 只接受图片、视频、音频类型，经 `ShellExecuteW` 打开，不拼接 `cmd /c start`，不打开可执行文件或快捷方式。

## STEP 13-A：AI 多模态（默认关闭）

- 仅 `main` 窗口授予 10 个 `ai_*` 命令：读/存配置、清密钥、测连接、读/清单条结果、单条识别、启动当前库批量、控制及查询队列。浏览、扫描、启动只读本地状态，不产生 AI 请求；出站仅来自显式测试连接、单条识别或启动批量。测试连接只发送固定文本。
- 请求由 Rust 发出，不增加 WebView CSP 例外。不跟随重定向；云端强制 HTTPS 并按应用代理设置出站，本地服务始终直连显式回环目标并固定 `localhost` 解析。连接测试和识别共享单并发，单次请求最多 30 秒、响应最多 256 KiB。仅 429/503 有界重试；批量遵守剪辑避让与手动暂停。
- API Key 由当前 Windows 用户 DPAPI 加密，落在私有 `ai_provider_key.dpapi`，不同于云同步授权和配置文件；设置读取只返回是否存在及掩码。请求头、服务端原始响应/错误及密钥不写库、不写日志；结构化结果若包含当前密钥则拒绝保存。
- 发出的是受限尺寸/大小的图像、关键帧拼图或音频片段，不上传原文件、文件名、路径、备注或全局标签。FFmpeg/FFprobe 用现有 Job 守护；每次提取私有随机暂存，读完切片即清理。`assetProtocol` 增加密钥文件和 AI 暂存目录的拒绝规则。离线 CDP 启动需通过临时根校验，Rust AI 再限制为本地 Mock。
- AI 结果独立存入 `asset_ai` 与 `asset_ai_fts`；不触碰手写备注或同步协议。只有用户点击候选词，前端才经既有标签命令追加标签。

## STEP 13-B：自然语言搜索与预设控制台

- 只向 `main` 增授 `ai_list_facets`、`ai_search_assets`、`ai_open_preset_console`，命令端同时校验窗口与 WebView 标签。不修改 CSP、协议范围和迁移。分类与情绪只统计作用域内有在线位置且已完成识别的素材。
- 默认搜索、筛选、删除扩写词和翻页均不联网。启用连接后，只有明确触发「AI 语义搜」才由 Rust 向已配置的服务商发请求：固定指令和最多 200 个 Unicode 字符的用户输入，不读取或添加任何文件名、路径、标签、备注、版权、媒体。查询框内用户自行输入的内容不是本地素材元数据，发送前应避免在这里输入敏感文字。
- 扩写沿用全局代理、HTTPS、明确回环旁路与不跟随重定向的连接规则，等待上限 10 秒；失败及限流保持本地结果。不落盘的缓存保留成功扩写（64 项、10 分钟），按连接、凭据及实际代理路由隔离；扩写返回通过严格 JSON 结构、类别和词法白名单及数量限制后才在本地使用。
- 控制台 IPC 只接受预设枚举：Qwen → `https://bailian.console.aliyun.com/`，Gemini → `https://aistudio.google.com/apikey`，DeepSeek → `https://platform.deepseek.com/api_keys`。由后端将固定 HTTPS 地址交给既有系统安全外开通道；自定义/本地无控制台、隔离模式禁止外开。切换服务或自定义地址不复用旧服务密钥。

## Windows 全局网络代理

- 「设置 → 网络代理」统一管理素材网（含下载）、AI 云端、Google OAuth 的令牌请求与 Drive API、Rclone。旧同步代理作为初始默认；显式保存全局设置后优先使用全局值。无需新增 IPC、CSP 或 capability。
- 跟随系统只读 Windows 当前用户的静态配置，不执行 PAC/WPAD，不探测端口，不改系统设置；只存在自动代理、读取失败或配置错误时报错，不自动直连。手动代理仅允许主机和端口，不支持在 URL 写凭据。使用代理时忽略系统的通用绕过列表，只保留应用定义的回环旁路。
- AI 本地服务、OAuth 回环回调、主窗口本地预览不经代理，外部 Google 登录页由系统浏览器自行联网。素材网在新建浏览器会话或重试切换路由时动态读取现行配置与 Windows 静态代理（同一存活浏览器会话内锁定路由，切换时等待旧进程退出后再启动）；AI 请求和云同步新任务读取现行配置。受管 Windows/WebView2 策略、系统 VPN 或 TUN 不由应用设置控制。

## 本机 MCP（STEP 13-C）

- 默认关闭；关闭不启动监听线程。仅以 IPv4 监听 `127.0.0.1`，默认 `39173`，正式端口范围 `1024..=65535`。仅 `POST /mcp`；GET/SSE 不提供。Host 仅接受 `127.0.0.1` 或 `localhost`（可带监听端口）；有 Origin 时必须是本机 HTTP(S) 源。安全头重复拒绝；不发 CORS 放行。鉴权失败 `401`，不返回内部路径。正文至多 256 KiB；写操作每批至多 200 条。协议兼容 `2025-03-26` 和 `2024-11-05`，不保留客户端会话。
- Windows 当前用户 DPAPI 加密独立存储 32 字节随机令牌；请求比较固定长度的令牌。应用私有 `mcp-private/` 在启动时通过资产协议 scope 递归拒绝；`mcp_config.json` 无令牌；`mcp_undo.json` 仅保存最近 20 个本地整理批次，不属于数据库或同步记录。剪贴板与目标客户端的配置文件可能保存明文，务必勿分享；重置后应替换旧配置。
- 以下六个命令由 capability 及后端窗口/子 WebView 标签双重检查，仅限 `main`：`mcp_get_status`、`mcp_save_config`、`mcp_rotate_token`、`mcp_copy_client_config`、`mcp_list_batches`、`mcp_undo_batch`。状态及轮换仅回脱敏尾号；显式复制才把含令牌的配置送至主窗口剪贴板。批次事件仅定向主窗口；不加 CSP 或远程 WebView 权限。
- 持令牌者可读取在线挂载内的素材摘要；只有独立整理权限开启，才可预览、实际整理或经 HTTP 撤销。设置内本地撤销不依赖外部写开关。删除类工具默认把原件送入 Windows 系统回收站，`to_trash=false` 必须显式给出才永久删除；回收前核对索引记录的大小、mtime 与 `fp1` 指纹，原件在导入后被替换、缺失或离线库中的条目不落地删除，逐项结果见 `error.receipt.items`。版权工具只按请求显式给出的字段覆盖基础状态，不写证书正文、不回传证书原文；`ai_queue_status` 只报告本机队列计数与失败统计，不返回提供方回复。工具不接受任意绝对路径，也不读取证书正文或凭据。移动和重命名不穿重解析点、不覆盖，失败反馈冲突。撤销不是备份：当状态漂移、原位占用或上次跨资源操作状态无法确认时，应先人工核对，不强制回滚；删除不进撤销日志，只能从系统回收站恢复原件。

## 版本检查和下载跳转

- `get_update_settings`、`set_update_preferences`、`check_for_updates`、`ignore_update_version`、`clear_ignored_update_version`、`open_update_release_url` 仅授予 `main`，Rust 同时核对窗口与 WebView 标签。更新偏好单独写入现有私有设置；不授予通用网络、Shell、文件系统或插件权限，不修改 CSP、DPAPI 或回收区。
- Rust 仅查询固定 GitHub Releases API，遵循应用代理设置，超时 5 秒且不跟随重定向。关闭自动检查不拦截用户显式手动检查；隔离模式阻断两类检查与下载跳转。检查不下载或执行附件，也不读取素材。
- 发布摘要仅作为文本渲染。发布地址在返回前和打开前均核验 HTTPS、GitHub 主机及 `Old-Paper/ClipEX/releases/` 路径；仅在用户点击后交给系统默认浏览器，不附加命令行参数。

## 格式例外（无法插入注释的文件）

| 文件 | 原因 | 替代说明位置 |
|---|---|---|
| `package.json`、`package-lock.json` | npm 要求严格 JSON | 本节；脚本含义见 README |
| `src-tauri/tauri.conf.json`、`src-tauri/capabilities/default.json` | Tauri 以严格 JSON 解析 | 本文件 |
| `src-tauri/Cargo.lock` | Cargo 生成 | 不维护 |
| `src-tauri/permissions/autogenerated/*` | tauri-build 自动生成 | `build.rs` 命令清单 |
| `src/types/generated/*.ts` | ts-rs 生成，历史绑定使用单行声明，STEP 12-D 与 STEP 13-A 新绑定由导出器补三行头注释；均禁止手改 | `src-tauri/src/models.rs` 头注释 |
| `src-tauri/icons/*` | 应用二进制与多尺寸图标 | 矢量源见 `src-tauri/icons/clipex-icon.svg` |
