<!-- 职责：划分 UI、Rust、数据库与外部进程的资源和所有权。 -->
<!-- 输入：挂载目录、用户命令、系统采样、已批准设置。 -->
<!-- 输出：可在 Windows 11 上逐项测量的运行约束与降级行为。 -->
# 运行架构

## 进程与数据流

| 所有者 | 输入与输出 | 资源边界 |
|---|---|---|
| React / TypeScript / Tailwind，单 WebView | 左栏目录、标签、颜色、星级；中栏 @tanstack/react-virtual 按行高和列数虚拟化瀑布流；右栏可折叠详情与备注 | 默认只装载可见区及少量预取卡片的 320px WebP；按字节淘汰图片缓存，卸载即归还对象 URL |
| Tauri v2 / Rust 主进程 | 窄 IPC 接收 UUID、分页游标、筛选条件；校验路径归属后签发本地资源 URL，返回 ts-rs DTO | 主进程独占调度、文件索引、凭据及 rusqlite；禁止 UI 执行任意 SQL、shell 或任意路径读取 |
| 索引与媒体 worker | 只读打开原件，FFprobe 获取流信息，FFmpeg 限时提取代表帧，生成最长边 320px WebP；按像素权重聚为 5 色，sRGB → D65 CIELAB | 建图并发初值 1，分批提交结果；解码失败保留占位图，取消清理未发布缓存 |
| Rclone Sidecar | 接收 Rust 构造的参数数组、专用配置、可取消任务 | 单实例、受 Job 管理，只访问获授权的备份范围，调度条件见同步协议 |

备注支持多行纯文本及轻量 Markdown，禁用 HTML 与远程资源。`Ctrl+Shift+N` 聚焦检查器，输入停顿 500ms 后合并写入，以提交回执显示“已保存”；切换素材或退出时 flush，失败保留草稿。编辑时携带基线版本，遇并发更新保留两稿。非空备注显示卡片角标。数字键 1–5 为当前素材打星，编辑器内保持文本输入。

原生拖出由 Rust 在 STA UI 线程构造 `IDataObject(CF_HDROP)` 和 `IDropSource`，调用 OLE `DoDragDrop`，仅允许 COPY 效果递交原件路径给 Premiere。先解析 UUID 并验证文件仍在授权根内，离线文件禁拖。跨完整性级别受 UIPI 限制，界面提示以相同权限启动两端。

## SQLite 与生命周期

- 仅在本地应用数据目录保存库、WAL、SHM、缩略图和配置。库可索引外置盘，断开时目录状态变为离线。每库一把 Windows 命名互斥锁，第二实例转交打开请求。检测库版本、执行迁移成功后才开放 IPC。
- 一个专用 writer 拥有唯一写连接。限长队列初值 256，优先持久化备注；满时扫描端停产，UI 编辑保留待写状态。使用 `BEGIN IMMEDIATE`，建图每批至多 100 条。事务内只写 SQL，文件 IO、HTTP 和解码均在事务外。
- Rust 启动连接在事务外设置 `foreign_keys=ON`、`journal_mode=WAL`、`synchronous=NORMAL`、`busy_timeout=3000`，核对 WAL 生效。在一个外层事务内按序执行待迁移 DDL、更新 `user_version`，成功提交后开放读池。NORMAL 在系统掉电时可能丢失最近提交。新连接重新设定连接级参数，读连接附加 `query_only=ON`。分页尽早结束读事务。BUSY 回滚后以 100/300/900ms 重试完整幂等事务，仍忙则报告占锁、保留待写内容。
- 空闲时执行 PASSIVE checkpoint，遇长读者延后，不强拆 WAL。导出大快照用 SQLite Online Backup API 分页制成本地一致副本，随即关闭源读取，从副本流式生成 JSON；临时副本永不进入上传清单。

## Windows 三层内存防御与剪辑避让

1. **WebView 堆**。设置档位 1GB / 2GB / 不限制，预算按 GiB 换算。创建 WebView2 环境前传 `--js-flags=--max-old-space-size=192` 或 `384`（MiB 初始试值），无限档不加。V8 old-space 不包含 DOM、GPU、解码器及 Rust 内存。用户切档需要安全保存后重建环境才能换启动参数。
2. **整树反馈**。每 2 秒取自有进程的 private committed bytes，覆盖宿主、专属 WebView2 环境关联进程和所有受管 Sidecar。按 PID + 创建时间去重，创建时间防 PID 重用，排除其他应用共享 Runtime。采样缺项记为未知并暂停后台任务。本轮达到预算 80% 即要求 UI 释放离屏图片及预览源，暂停建图、停止同步；连续 3 次低于 65% 再逐项恢复。无限档关闭预算阈值，仍遵守剪辑避让与队列上限。
3. **子进程归属**。主进程与自有 worker 使用 `BELOW_NORMAL_PRIORITY_CLASS`。Rust 为每个 Sidecar 任务建立不可继承句柄的 Job Object 并设 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`；`CREATE_SUSPENDED` 启动，纳管成功才 ResumeThread。分配失败终止悬挂进程并报告。退出或取消关闭对应 Job 的最后句柄，回收后代；不使用会在预算处杀掉前台的硬内存上限。

每 5 秒按不区分大小写的 basename 检测 `Adobe Premiere Pro.exe`、`AfterFX.exe`、`Adobe Media Encoder.exe` 及自定义表。首次命中即终止 Rclone 任务树、暂停后台建图、取消在途建图、安全保存编辑，运行预算立即取 1GiB。保留用户档位，连续两次未命中再恢复它并重评内存和闲时条件。优先顺序为剪辑避让、内存压力、闲时后台。运行时降档靠释放缓存及停工生效，堆参数在下次创建环境时应用。5 秒是发现上限的目标周期，系统调度可能增加延迟。

自动同步要求四项同时成立：无黑名单进程、空闲 ≥ idle_secs、整机 CPU <25%、内存低于预算 80% 且已解除压力。无限档沿用有效采样要求。UI 的“手动立即同步”跳过键鼠空闲等待，仍检查 CPU、剪辑进程与内存，显示阻塞原因。

## 预览只有一套解码器入口

- 全窗口各持有一个隐藏 `<video>` 与 `<audio>`，以素材 UUID + 请求代数取消旧任务。悬停达到当前设置的延迟后，确认卡片仍在视口，从 `convertFileSrc` 加载受 scope 限制的本地流，验证 Range 请求；图片则从缩略图渐进放大。延迟值由设置项驱动，本文不写死毫秒数。空格进入或退出全屏，同一媒体元素更换展示位置。
- 移出、换卡、离屏和内存压力均取消计时、`pause()`、移除 `src` 后 `load()`，释放监听器和大图引用。解码器最终回收时间由 WebView2 决定。
- 播放路线由 `src-tauri/src/media/transcode.rs` 的 `select_route` 单一决定，不再按容器名或编码名一律回退封面：编码与容器均被 WebView2 原生支持时直通；`mkv`/`mov` 且视频为 H.264 且源不超过 1 GiB 时走零重编码重封装缓存；其余（含 H.265/HEVC、非 8bit 4:2:0、奇数尺寸、无原生解码组合）进入单槽受限实时转码——悬停上限 960×540、Quick Look 上限 1920×1080，软件 VP8（`libvpx -deadline realtime`）+ Opus（有音轨时），WebM 流输出，`-crf 25`、`-maxrate 5000k`，悬停另加 `-readrate 1`。只有路线不可用（缺 FFmpeg、解码失败、超时或 `video_preview_unavailable`）时才回退 320px 封面并给出原因，用户可改用系统播放器。音轨容器（无视频流）按音频直通或重封装处理。

## 保留的扩展点

`on_asset_indexed(asset_id)` 在索引提交成功后投递，`on_idle_tick(budget)` 只在调度闸门开放时投递。低优先级有界消费者可取消、重复投递须幂等，订阅者不得持有写连接。`StorageProvider` Trait 仅约定列出对象、读取流、上传对象及取消；初期一个 Rclone 适配器。调度与版本合并在 Rust 主进程，不下沉到适配器。

阶段 4 可挂接 OpenAI 兼容识图。默认关，需明确选择端点和目录白名单，只发 320px 缩略图；每次发送前重判路径和闲时，初值 1 RPM、并发 1。结果按 UUID 与指纹写独立本地建议缓存，保留来源。仅在用户点击采纳且备注版本未变时追加为用户操作，绝不自动替换手写备注。
