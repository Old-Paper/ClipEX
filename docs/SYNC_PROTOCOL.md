<!-- 职责：规定 Google 授权、媒体传输、快照收敛与恢复。 -->
<!-- 输入：用户选择的库、目录、账号、代理和当前资源状态。 -->
<!-- 输出：可取消的备份任务、可校验的远端对象和合并结果。 -->
# 同步协议 v1

## 首次连接与授权续期

1. 用户点击连接 Google，应用在 `127.0.0.1` 绑定随机可用端口，生成一次性 state 和 PKCE verifier，挑战为 `BASE64URL(SHA256(verifier))`，方法 S256。注册 Desktop OAuth client，在系统浏览器发起授权，redirect_uri 使用刚绑定的精确 loopback HTTP 地址。
2. 仅请求 `https://www.googleapis.com/auth/drive.file`、`openid`、`profile`、`email`，附 `access_type=offline`、`prompt=consent`。核对回调路径、state、错误码与有效期，仅消费一次，180 秒超时或取消即关闭监听。Rust 经 TLS 用 code、完全相同的 redirect_uri 和 verifier 换 token 并取得用户资料。应用不随包分发 OAuth 凭据，由用户提供 Desktop OAuth client ID 与 secret。
3. 按当前用户 DPAPI 保护离线凭证。执行 Rclone 时生成该账号专用 `rclone.conf`，写 `type=drive`、同一 client_id/client_secret、`scope=drive.file` 与标准 token JSON。Rust 通过 Drive API 查找或创建应用可访问的备份目录（默认 `ClipEX_Backup`），记住 ID 并以 `root_folder_id` 锚定。同名项有歧义时拒绝运行，禁止扩大 scope。
4. Rclone 配置使用其原生加密格式，单次随机密码只在内存中保留，以子进程私有环境提供 `RCLONE_CONFIG_PASS`，不使用命令行明文。配置和工作目录位于应用私有数据目录，IPC 不回传子进程原始日志、参数、路径、OAuth 授权码、token、verifier 或凭据。未观察的调用仍丢弃 stderr；传输调用在原 Job 内继承管道，使用 `--stats 500ms --stats-log-level NOTICE` 连续排空 stderr，只解析 `stats` 的字节与文件计数，其他行不落盘、不转发。主窗口按 250ms 节流接收变化后的脱敏进度，同步结束即时清除，状态查询也提供最新进度。同步失败仅传固定诊断分类，界面可据此显示官方退出码 1–10，未知退出状态不显示原数值。
5. 每个账号共用一把凭据锁。Rclone 在执行期间独占配置与刷新权，退出后 Rust 在锁内读取并接收最新 token，再允许其它请求刷新。仅在配置完整时替换凭据缓存，invalid_grant 转待重授权。登出停止任务、可选撤销 Google 授权并清除本机凭据，保留远端备份。

**代理。** `system` 查当前用户 Windows Internet Settings 的静态代理，接受 `host:port` 或按协议配置；检测到 PAC/自动检测设置时拒绝并提示改用手动代理或显式直连。`manual` 接受 HTTP、HTTPS、SOCKS5、SOCKS5H URL，拒绝凭据、查询、路径与控制字符；`direct` 不继承宿主代理。Rust 换票、Drive API 与 Rclone 共用解析结果；子进程附加 `NO_PROXY=localhost,127.0.0.1,::1`。系统浏览器沿用自身代理设置。

## STEP 10-P2-C：Google Drive 回收站预检

- 单向备份、拉取恢复、双向同步共用远端预检。复用现有 OAuth 凭据与代理/TLS 客户端；优先使用已绑定 ID，未绑定时按现有规则在 My Drive 根下按名称查找或首次创建，预检通过后才保存绑定。同名项仅有可见的回收站版本时不自动创建替代目录。
- 在准备 Rclone 之前，仅对目标调用 `GET /drive/v3/files/{folder_id}?fields=id,mimeType,trashed&supportsAllDrives=true`。只在请求成功、返回 ID 与目标一致、`mimeType` 为 `application/vnd.google-apps.folder` 且 `trashed` 明确为 `false` 时放行。预检总超时 30 秒；目标不可访问、响应非法或无法确认状态均拒绝放行。离线本地别名不调用 Drive API。
- Drive v3 的 `trashed` 已包含从上级目录继承的回收站状态。`drive.file` 可以访问目标但无权读取其上级，因此不再请求任何上级目录。目标的 `trashed=true` 返回 `remote_root_trashed`，不启动 Rclone，结束时清空同步进度。请在网页版「回收站」还原被移入的目标或上级目录后重试。弹窗关闭不清除设置页提示；连续失败只提醒一次，成功同步后重新允许提示。
- 目标预检收到 `404` 时返回 `remote_root_missing`，用固定提示区分本次使用已保存的绑定，还是按名称查找或创建后检查。请使用已连接账号在 Drive 网页按原备份名称查找，检查目录及其上级是否在回收站，找到后还原再试；网页可见不代表 `drive.file` 可见。不要手动建同名目录；仅在明确要从头备份时才在同步设置换用新名称。既有绑定不自动重建，不扩展 OAuth scope 或应用权限。预检不锁定 Drive 目录状态，不能防止通过检查后才发生的移动或删除。

## 远端目录与三个模式

```text
<remote_root>/                            # 默认 ClipEX_Backup，按 folder ID 锚定
  <mirror_dir_name>/...                   # 原目录、原文件名
  _ClipEX_Meta/<library_id>/
    metadata/<device_id>/                 # <snapshot_id>.json 与同名 .commit
    roots_manifest.json
    bisync/<pair_id>/                     # 专用双向交换目录
  _历史回收/<YYYY-MM-DD_HHMMSS>/<mirror_dir_name>/...
```

| 模式 | 输入、动作与保护 |
|---|---|
| 单向备份（显式启用） | 逐个镜像所选根。在首个 `sync` 前验证所有根的身份、目录、可读性与私有数据隔离，并固定根和祖先句柄。镜像保留原名，同名根按 Windows 大小写规则消歧；保留名、盘符根和不安全名称使用安全名称加稳定 UUID 后缀。遇到未知归属或重复云端目录停止，不接管已有内容。 |
| 手动拉取恢复 | 先合并经校验的已提交快照，再按根清单逐个 `copy --ignore-existing` 到独立恢复目录下的同名子目录。跳过已有文件，不下载归档、元数据目录、旧 UUID 目录或未登记目录。 |
| 闲时双向同步 | 专用本地交换目录与 `bisync/<pair_id>` 配对；拒绝与挂载根或私有数据相交。继续使用 `--conflict-resolve none --conflict-loser num`、独立本机工作状态和人工初始化/审核；不会自动 `--resync`。 |

- 镜像使用 `sync --track-renames --track-renames-strategy hash --checksum --delete-after --backup-dir <同一远端的历史时间戳/镜像名>`。支持共同哈希与服务端移动时，内容不变的改名或移位可以直接移动；纯改名不要求再保留一份旧路径。覆盖与删除的旧文件走归档，历史不是完整快照；使用 UTC 时间戳，若已存在则顺延至空闲秒。取消或故障可能留下部分媒体变更，不能把 `.commit` 当作跨根的事务。
- 镜像/恢复启用 `--ignore-case --create-empty-src-dirs --drive-skip-shortcuts --drive-skip-gdocs`，不使用 `--copy-links`/`-L`、`--ignore-errors` 或 `--delete-excluded`。排除 `desktop.ini`、`Thumbs.db`、`.DS_Store`、`~$*`、`*.tmp`、`.clipex*` 及其目录子树，以及 `*.db`、`*.sqlite`、`*.sqlite3`、`*-wal`、`*-shm`、`*-journal`、`oauth_tokens.bin`。所选根是镜像源，不再按扫描索引过滤；只选择专用素材目录，不要把其他敏感文件放进去。
- `roots_manifest.json` 按库校验版本、根 UUID 和单层名称。本地以原子方式暂存，再上传整个对象。新根先预留以便失败重试；全部根成功后发布清单，恢复忽略待完成预留。取消勾选不删除旧镜像或清单记录。每个云端备份根只允许一个写入端；不支持跨设备写锁，也不应手动修改镜像或清单。备份和恢复时避免并行改动源或目的目录。
- 所有 Rclone 操作仍由低优先级 Windows Job 托管，固定 `--buffer-size 16M --transfers 1 --checkers 1 --use-json-log --multi-thread-streams 0 --retries 1 --low-level-retries 1`，继续沿用代理、配置环境隔离和守护避让。旧 `<remote_root>/<library_id>/` 无读取回退、迁移或自动清理。

## 闲时调度状态机

| 状态 | 转移条件与动作 |
|---|---|
| 未配置 / 等待 | 已授权且有任务后进入候选；手动拉取也要排队。用户取消则撤销队列 |
| 剪辑避让 | 每 5 秒检测黑名单，一次命中即终止 Rclone Job、暂停建图并采用 1GiB 档；连续两次无命中后重新评估 |
| 内存压力 | 有效预算达到 80% 或进程采样未知即停工；有效采样连续三次低于 65% 后解除压力，仍须通过其他闸门 |
| 自动可运行 | 四项同时成立：无黑名单进程 AND `GetLastInputInfo` 空闲 ≥ `idle_secs`（默认 300 秒）AND 最近 5 秒整机 CPU <25% AND 内存低于预算 80% 且压力已解除。CPU 用 GetSystemTimes 差分，空闲用匹配位宽的 tick 差。无限档只免除预算比较，各项采样未知则等待 |
| 手动立即同步 | UI 按钮提交一次任务，仅跳过键鼠空闲条件。仍须授权有效、无黑名单、CPU <25% 且内存允许。未通过时排队并显示原因 |
| 执行 | 拉起前和执行中按本次任务的自动或手动条件重判。剪辑或内存压力立即终止，其他必要条件失效则停止传输并回到等待 |
| 中断 / 错误 | 未确认结果保留任务 ID 以核对远端；网络失败指数退避（5 秒至 5 分钟），配额或鉴权失败遵从 Retry-After 或转人工。bisync 异常保留双方列表、工作锁与日志，先核对状态并 dry-run，禁止自动解锁或无条件 `--resync` |

## STEP 09 实现边界

- 同步初始为 `disabled`；显式配置模式、挂载根选择和库 ID 后启用。现行恢复按上节方案 B 写入独立目录，绝不覆盖；按快照选择、恢复预览和挂载由后续界面处理。
- 每次执行创建独立加密配置和仅存于进程内的随机密码，运行后删除；崩溃后残留的配置没有可用密码，断开时清理。断开只清本机凭据，不撤销远端授权或删除备份；在途操作须先取消，等单飞租约释放。
- 手动调用不等键鼠空闲或 CPU 样本，但仍执行同样的剪辑、内存和权限校验；未获准立即返回，不排队。阶段 3B 一段连续空闲最多触发一次，不含独立退避、跨机租约或自动初始化/修复 `bisync`；同一 pair 由用户保证唯一执行设备。

## 快照发布、恢复与冲突

- 先从本地一致读视图生成完整 v1 JSON，再写每设备独立的不可变 snapshot_id 对象。上传完成后最后发布 `.commit`（snapshot_id、字节数、SHA-256）；拉取只认标记完备且校验相符的对象（包括同设备备份）。同键重复或身份/校验不符则报错。元数据永不交给 `bisync`，各设备快照独立拉取合并。
- envelope 与 `asset`、`note`、`labels` 三种记录的精确字段见数据库契约。校验库 ID、schema_version、UUID、时钟、颜色/文本/JSON 类型和大小上限，拒绝未来版本与同键多条。未通过验证先隔离，禁止部分应用无效快照。STEP 09 对超过 64 MiB 或 25 万条记录的输入报错，不降级为部分导入。
- 本地编辑时 `updated_at=max(UTC毫秒, 当前记录时间+1)`；收到的时间和作者原样保存。远端时钟比本机快超过 5 分钟则隔离并提示校时。对同库、同 kind、同 asset_id，按 `(updated_at, device_id, SHA256(JCS(data)))` 字典序取大者。device_id 为小写 UUID，比对 UTF-8 字节；摘要用小写十六进制。JCS 指 RFC 8785，tags 先按 UTF-8 排序、colors 按 slot 排序，数值须有限。相同排序键重放为空操作。
- `labels.colors` 接受 0–5 项，槽号从 0 连续；保留原色槽及 LAB 值。v1 字段、记录时钟和合并规则不变，但旧版的 0 或 5 项校验会拒绝 1–4 色的快照；同步设备应先升级再交换此类快照。
- 不同内容发生竞争时，先将落选记录按库、记录键、版本及摘要写入本机私有冲突档，落盘后才允许该次提交。历史不同也可能存档，为可恢复性付出磁盘开销。写档失败保留原库并暂停。试图恢复某份冲突时按新本地编辑生成更大时间戳。不同 kind 各自合并，labels 整组替换，缺项不删除。
- asset 行、备注、标签组与子行通过单写者在单一 `BEGIN IMMEDIATE` 事务提交整个快照。中断或失败后重放；已有相同排序键的记录不再更新。快照排除 locations、media_meta 和缩略图，恢复后由本机扫描补齐。v1 不传播原件删除，清空备注/标签必须是具备较新时间戳的显式记录。快照与冲突副本清理采用人工保留策略，阶段 3 再定配额。

### STEP 10-P2-D：左栏文件夹排序

- v1 快照可选 `folder_orders`（缺省为空）。每组仅有 `mirror_dir_name`、`parent_rel_path`、`entries: [{name, seq}]`、`updated_at`、`device_id`；根层父路径为 `""`，子路径用 `/`，`seq` 为有限浮点数（允许负数、微值）。仅导出当次勾选且具有已完成 `roots_manifest.json` 映射的挂载根；排序载荷没有本机挂载根 ID、盘符或绝对路径。方案 B 完成镜像传输后生成快照，仍先上传 JSON、最后上传 `.commit`；快照不进入交换目录。
- 排序字段单独限流校验：每快照最多处理 4096 组、65536 项，每组 4096 项、排序区 16 MiB、父路径 4096 UTF-8 字节；非法镜像名、路径段、作者 UUID、时钟或非有限/非法条目丢弃，不改变已有记录校验、提交标记和摘要规则。显式空列表是排序组清空记录；非空但全非法的组不是清空记录。
- 对同库、同 `(mirror_dir_name, parent_rel_path)`（大小写折叠），按 `(updated_at, device_id)` 取大者，不交叉覆盖不同父组。相同本地版本重放不重写；远端同版本异常载荷归并使用固定比较。仅接受清单中已完成镜像；本地按清单根 ID 优先，其次按唯一的大小写不敏感目录名匹配。比较过本地组时钟后原子写 `folder_order.json`；无法映射的组按库、镜像和父目录写入 `pending_by_mirror`，挂载同名恢复根时认领并清理缓存，不覆盖更新的本地组。
- 保留 P2-A 的 `roots` 排序映射，`group_versions` 缺省为空；旧组无有效本地版本，首次导出用 `updated_at=0` 和出口设备 UUID。变更的组使用本机身份，`updated_at=max(UTC 毫秒, 该组已知时钟+1)`；同级重排、新建、跨父组移动、重命名、删除、还原与 Billfish 导入纳入版本管理。挂载认领后正常刷新库；同步落盘已挂载根的新排序时主窗口收到无路径通知，并用进程内修订号及状态轮询补偿来刷新树。

### STEP 12-B：版权溯源与证书

- v1 快照可选 `asset_rights` 数组，缺省为空。不改变 `_ClipEX_Meta` 路径、JSON 后提交标记的顺序、方案 B 媒体镜像参数或排除规则。当前版本兼容无此字段的旧快照；不识别该字段的严格旧客户端需升级后再拉取新快照。
- 每条为同一快照已有 `asset` 记录的便携 `asset_id`，附版权状态、来源平台／作者／HTTP(S) URL／平台素材 ID／协议标签、下载 UTC 毫秒、证书原文／存档 UTC 毫秒及 `(updated_at, device_id)`。仅导出已选备份根下存在非空版权内容或非默认状态的行。导出不附加本机绝对路径、盘符或根 ID；用户录入的溯源文本和证书原文会上传，请勿在其中填写不应共享的信息。
- 独立捕获 JSON `RawValue`，版权扩展最多 4,096 条、序列化后 16 MiB，单证书不超过 256 KiB（UTF-8 字节）。拒绝异常 UUID、时钟（快于本机超 5 分钟）、未知授权状态、非法链接、过长字段及不属于同一快照便携素材的条目；不合规扩展或条目与备注、星级、标签及排序隔离。核心快照 64 MiB 上限、身份和提交标记校验继续生效。
- 应用核心素材后，在同一 SQLite 单写者事务内按 `(updated_at, device_id)` 取较大者；相同版本重放不改写，也不把版权证书写入普通备注冲突档。挂载并扫描恢复目录时，无本机位置的版权素材可按大小和内容指纹认领原 UUID，仅在库内与本轮扫描均无竞争身份时绑定；不从远端读取本机路径。清空证书或其他字段会随仍有版权内容的记录同步；完全清空且回到 `unverified` 不导出清空标记，远端历史版本不会因此被删除。
