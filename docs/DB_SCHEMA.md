<!-- 职责：定义本地索引、搜索、重绑和便携记录。 -->
<!-- 输入：文件观察、用户编辑、v1 元数据快照。 -->
<!-- 输出：稳定 UUID、可恢复的元数据与可验证的查询语义。 -->
# 数据库契约 v1

## 迁移入口

库与私有 library_id 描述文件存于本地应用数据目录，设备安装时独立生成 device_id。Rust 启动期取得库互斥锁，关闭读池。事务外配置 `foreign_keys=ON`、`busy_timeout=3000`、`journal_mode=WAL`（确认返回 wal）、`synchronous=NORMAL`。检查 `user_version`，仅空库从 0 开始，相同版本跳过，高版本停止写入。升级前制作一致备份。运行器开启一个 `BEGIN IMMEDIATE`，在同一连接按序执行所有待应用纯 DDL 文件，设置目标 `PRAGMA user_version` 后提交。任一步失败即回滚整个事务。

## 表、键和访问方式

全部业务 UUID 和设备 ID 在 Rust 入口验证为小写规范串，SQL 负责键、范围、唯一性及外键。SQL 中的 `updated_at` 为 UTC Unix 毫秒，含义是这条便携记录的最后内容修改。`device_id` 为最后编辑设备。时间与作者均不因导出、重绑或接收快照而改变。

| 表 | 主键 | 列、关系与索引用途 |
|---|---|---|
| roots | root_id | 本机挂载，display_path 用于显示，path_key 唯一。根路径规范化、拒绝重叠挂载 |
| assets | asset_id | UUID v4 永久身份。size_bytes、fingerprint、rating（0 未评，1–5 星）、时钟、作者、extra_json。assets_fp 缩小候选，assets_rating 支持稳定筛选分页 |
| locations | asset_id | 本机位置可缺省。rel_path 与 file_name 保留原拼写，file_mtime 为 Unix epoch 起算的 100ns 刻度（仅本地 i64），missing 表示上次完整扫描确认缺失。live_path 按根和 path_key 唯一定位在线文件，locations_tree 支持目录扫描。locations_name 支持 NOCASE 等值与前缀检索，任意位置子串需扫描候选名 |
| media_meta | asset_id | 本机探测记录。media_type 为 image/video/audio/other，ext 为小写无点扩展名（无扩展时为空串），width/height 为像素，duration_ms 为毫秒，video_codec 可空。thumb_status 为 pending/ready/failed/unsupported，thumb_rel_path 相对于缓存根，indexed_at 为 UTC Unix 毫秒。media_type_filter 支持按类型过滤 |
| notes | note_row | 本地 INTEGER PRIMARY KEY 映射 FTS rowid。asset_id 唯一外键，每素材一份多行 body、时钟、作者、extra_json。UPSERT 不换 note_row |
| note_fts | rowid | FTS5 external-content 虚表，唯一检索列 body，内容源 notes，content_rowid=note_row。内部 shadow 表归 SQLite 管理，不参与迁移业务或快照 |
| label_sets | asset_id | 整组标签与主色的时钟、作者及 extra_json。每次替换与两个子表同事务，清空仍保留组行 |
| asset_tags | (asset_id, tag) | NFC、区分大小写。写入与导入均按 `/` 分段，去每段首尾空白，折叠重复斜杠，去空段并重连。空结果拒绝，规范化后去重。` 特效 // 火焰 ` → `特效/火焰`。父级筛选匹配完整标签或以父级加 `/` 开头的后代。tags_filter 支持按标签反查 |
| asset_colors | (asset_id, slot) | slot 0–4 按代表像素权重降序。l 范围 0–100，a/b 范围 −128–127。colors_l 先筛 L ± 阈值，再按 ΔE76 欧氏距离精筛 |

成功提取主色后写入 1–5 个色槽，槽号从 0 连续；单色素材可只占一个槽，尚无主色时允许空组（包括只有标签的组）。快照导出及导入保留实际色槽，不补色、不重排，继续校验槽号及有限的 LAB 取值。extra_json 持久化 JSON 对象字符串，API 侧为对象。仅注册为可携带的扩展键进入便携记录，导入保留允许命名空间内的未知键；本机缓存、路径、令牌禁止放入此字段。移除挂载保留元数据，禁止通过删根级联遗失备注。

## 卡片查询与类型契约

Rust 定义 `AssetCardView` 并用 ts-rs 导出，分页查询从 assets LEFT JOIN locations、media_meta，EXISTS 检查非空 notes.body。卡片按 asset_id 唯一返回。

| TS 字段 | 取值 |
|---|---|
| asset_id、rating | UUID 字符串、0–5 星 |
| file_name、media_type | `string 或 null`、`image/video/audio/other` 枚举或 null，缺位置或待探测时分别为空 |
| width、height、duration_ms | `number 或 null`，未知或不适用时为空 |
| thumb_rel_path、has_note | `string 或 null`（仅 ready 且有路径时返回）、`boolean`（备注非空） |

`media_meta` 与 `locations` 仅由本机维护，JSON 快照只导出 asset、note、labels。恢复后重新探测媒体、生成缩略图。

## 中文搜索与写入

INSERT 写新词，DELETE 附旧文本清词，UPDATE 先删旧词再加新词，与源表同事务。禁止 `INSERT OR REPLACE` 绕过清词。用 FTS5 `integrity-check`（rank=1）核对，修复时从 notes 执行 `rebuild`。

全局框默认取文件名命中与备注命中的 asset_id 并集，去重后统一筛选和分页。输入去除 Unicode 空白后按 Unicode 标量个数路由，空串清除筛选。≥3 字符的备注分支用 `note_fts MATCH ?`，绑定双引号短语并将内部引号加倍。1–2 字符在 notes.body 做大小写无关的字面子串匹配。文件名分支对所有长度都查 locations.file_name。两处子串匹配均用 `instr(casefold(列), casefold(?))>0`，由 Rust 在搜索连接注册 Unicode casefold 函数。全局短词扫描支持取消。

## 快速指纹与重扫

先按 `(root_id,path_key)` 查在线位置，JOIN assets 比较 `size_bytes` 与本地 `file_mtime`。两项均未变时跳过指纹读取，pending 缩略图仍可单独重试。新路径或任一值变化才读样本，成功后同事务更新本地观测值。保留 mtime 且大小相同的原地改写可能漏检，强制重扫绕过快路径。

1. `fp1:` 加小写 SHA-256 十六进制。输入顺序固定为 ASCII `ClipEX-fp1`、文件长度 u64 小端、采样字节。长度 ≤128 KiB 读取全体一次，较大文件顺序拼接头、尾各 64 KiB。读取前后核对长度、最后写入时间和文件标识，变化、锁定或读错时推迟入库。
2. 先枚举可访问根，暂存观察结果；路径键解析绝对路径、分隔符、卷和目录大小写语义，拒绝逃出根的重解析点；保留原拼写。根离线、权限不足、扫描取消不能推导缺失。完整扫描后再统一匹配，避免先扫到新名时误判为复制。
3. 路径与指纹皆相同则沿用 UUID。路径相同内容已换且无可靠文件身份时保留旧缺失行、创建新 UUID。新增路径若只对应一个已确认缺失的旧候选，且本轮只有一个新候选、无同指纹在线副本，则自动重绑，仅更新 locations。手动恢复时可显式把云端 UUID 对应的文件接回。
4. 旧件仍在线，按新素材处理。多个候选、扫描不完整、指纹版本不兼容时保留独立记录并提示比对。全量 SHA-256 只有在两边文件可读或已有可信全量摘要时才能消歧。抽样碰撞仍可能唯一误绑，界面需能撤销位置关联，保留两个版本供人工核对。

重扫当前挂载根时，伴生文件、临时下载、系统元数据及历史元数据目录不会参与指纹匹配。命中同一规则的旧索引（包括已标记缺失的行）按素材删除；SQLite 外键和 FTS 触发器清理从属记录。此清理不删除磁盘原件，计数独立于「标记缺失」。

## JSON 快照契约

下例展示一份完整的空标签/主色快照。fp1 示例为占位摘要。JSON 中 size_bytes 使用十进制字符串，Rust 映射为范围 0..i64::MAX 的整数，避免 TS 舍入。毫秒限制在 JS 安全整数内。

```json
{
  "schema_version": 1,
  "library_id": "21111111-1111-4111-8111-111111111111",
  "device_id": "22222222-2222-4222-8222-222222222222",
  "snapshot_id": "23333333-3333-4333-8333-333333333333",
  "exported_at": 1800000000003,
  "records": [
    {"kind":"asset","asset_id":"24444444-4444-4444-8444-444444444444","updated_at":1800000000000,"device_id":"22222222-2222-4222-8222-222222222222","data":{"size_bytes":"1024","fingerprint":"fp1:0000000000000000000000000000000000000000000000000000000000000000","rating":4,"extra_json":{}}},
    {"kind":"note","asset_id":"24444444-4444-4444-8444-444444444444","updated_at":1800000000001,"device_id":"22222222-2222-4222-8222-222222222222","data":{"body":"日落时的街道\n可作转场","extra_json":{}}},
    {"kind":"labels","asset_id":"24444444-4444-4444-8444-444444444444","updated_at":1800000000002,"device_id":"22222222-2222-4222-8222-222222222222","data":{"tags":[],"colors":[],"extra_json":{}}}
  ]
}
```

每份快照含导出时的全量便携记录；`exported_at` 是 UTC 毫秒，允许早期 v1 快照省略。STEP 09 上限为 64 MiB、25 万条记录。导入先校验 envelope、记录唯一性及字段类型，再在单一 `BEGIN IMMEDIATE` 事务校验引用，按 asset → note/labels 写入；同一素材的三个 kind 分别比较时钟。缺失记录表示没有观察到，明确删除备注用空 body，删标签或颜色用新集合，移除星级用 0。冻结的 v1 资产表没有软删除列，不依赖缺项推断删除，也不传播物理删除。合并排序与冲突副本见同步协议。
