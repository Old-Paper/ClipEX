// 职责：集中格式化同步状态、时间、账号与安全错误摘要。
// 输入：ts-rs 生成枚举及同步 IPC 拒绝值。
// 输出：中文界面文案；不显示后端原始错误文本或敏感参数。
import type { BisyncReason } from "../types/generated/BisyncReason";
import type { BisyncState } from "../types/generated/BisyncState";
import type { SyncMode } from "../types/generated/SyncMode";
import type { SyncPhase } from "../types/generated/SyncPhase";
import type { SyncState } from "../types/generated/SyncState";

export const syncModeText: Record<SyncMode, string> = {
  disabled: "关闭自动同步",
  backup: "闲时单向备份",
  idle_bisync: "闲时双向同步",
};

export const syncStateText: Record<SyncState, string> = {
  idle: "空闲",
  authorizing: "等待授权",
  syncing: "同步中",
  paused_by_guard: "资源守护已暂停",
  error: "同步异常",
};

export const bisyncStateText: Record<BisyncState, string> = {
  ready: "已就绪",
  needs_init: "需要初始化",
  needs_recovery: "需要恢复",
};

export const bisyncReasonText: Record<BisyncReason, string> = {
  ready: "已找到有效的双向同步工作清单，可以执行常规双向同步。",
  not_initialized: "当前交换对尚未初始化。请先核对两端的文件，再确认初始化。",
  listings_incomplete: "双向同步清单缺失或不完整，常规双向同步已停用。",
  interrupted: "上一次双向同步未完整结束，常规双向同步已停用。",
  unsafe_workspace: "应用无法安全使用当前工作目录。请核对交换对设置与本地目录；在问题解决前不能初始化或恢复。",
};

export const syncPhaseText: Record<SyncPhase, string> = {
  authorize: "等待浏览器授权",
  preflight: "同步准备检查",
  refresh: "刷新授权",
  prepare_remote: "准备远端目录",
  prepare_rclone: "准备 Rclone",
  download_metadata: "读取云端快照",
  export_metadata: "导出本地快照",
  backup_media: "备份媒体",
  restore_media: "恢复媒体",
  bisync_media: "双向同步媒体",
  upload_metadata: "发布云端快照",
};

const manualProxyError = "手动代理地址无效。请输入带主机和端口的 HTTP(S) 或 SOCKS5(H) 地址（例如 http://127.0.0.1:7890），不要包含账号、密码、路径或查询参数。";
export const REMOTE_ROOT_TRASHED = "remote_root_trashed";
export const REMOTE_ROOT_MISSING = "remote_root_missing";
const remoteMissingTitle = "无法访问云端备份目录。";
// Only exact current headings are recognized; older or unknown text gets generic guidance.
const remoteMissingTitles = new Set([
  "无法访问云端备份目录（使用了已保存的目录绑定）。",
  "无法访问云端备份目录（本次按名称查找或创建）。",
]);
const remoteMissingGuidance = [
  "1. 检查回收站：用已连接的 Google 账号在 Drive 网页按原备份名称查找，确认目录是否改名，或目录及其上级是否在回收站；如在，请还原后重试。",
  "2. 检查应用权限：网页能看到的目录，ClipEX 也可能因 drive.file 仅允许访问已向应用授权的项而看不到。不要手动新建同名目录；只有打算从头备份时，才在同步设置中换用新名称，由 ClipEX 创建并绑定。",
].join("\n");
const errors = new Map<string, string>(Object.entries({
  [REMOTE_ROOT_TRASHED]: "云端备份目录或其某个上级目录在 Google Drive 回收站中，已中止同步。请在 Google Drive 网页版「回收站」还原被移入回收站的目录后重试；回收站内的内容将在 30 天后被永久删除。",
  [REMOTE_ROOT_MISSING]: remoteMissingTitle,
  guard_paused: "资源守护已拦截同步：剪辑软件正在运行，或内存压力触发了降载。请退出避让软件或等待内存压力解除后重试。",
  rclone_missing: "未检测到 rclone.exe。请将它放入应用 sidecar/ 目录，或加入系统 PATH 后重启应用。",
  bisync_review_required: "当前交换对未就绪，常规双向同步已停止。请在「双向同步健康」重新检查，并按提示核对两端文件。ClipEX 不会自动运行 --resync。",
  needs_init: "当前交换对尚未初始化。请在「双向同步健康」核对两端文件，再确认初始化。",
  needs_recovery: "当前交换对的清单或工作状态异常。请在「双向同步健康」查看原因，再决定是否恢复。",
  bisync_confirmation_stale: "确认已失效，交换对或工作清单可能已变化。请重新检查双向同步状态后再确认。",
  bisync_preparation_collision: "两端存在不能安全合并的同路径文件。请先备份并人工核对两端的文件，再重试初始化或恢复。",
  media_conflict_stale: "该媒体冲突或其候选文件已变化。请刷新媒体冲突并核对两端，不要强制覆盖。",
  media_conflict_pending: "此冲突有未完成的处置。请用先前选择的素材库和版本继续，不要改选。",
  media_conflict_exchange_changed: "交换对中还有其他未同步的改动。请核对两端并先运行常规双向同步，再继续处置冲突。",
  media_conflict_target_exists: "目标已有不同文件，未覆盖。请核对目标文件；若处置已经开始，请重试原选择和目标。",
  invalid_proxy: manualProxyError,
  invalid_proxy_url: manualProxyError,
  proxy_invalid: manualProxyError,
  proxy_unsupported: "系统使用了不受支持的代理配置。ClipEX 不执行 PAC/WPAD，请前往「设置 → 网络代理」改用手动代理或显式直连。",
  oauth_not_configured: "请先保存自托管桌面端 OAuth Client ID 和 Client Secret。",
  oauth_required: "请先连接 Google 账号，或重新授权后再试。",
  oauth_timeout: "等待 Google 授权超时，请重新发起授权。",
  oauth_cancelled: "Google 授权已取消。",
  oauth_denied: "Google 授权请求被拒绝。请在系统浏览器中重新授权。",
  sync_busy: "已有同步或授权任务正在运行，请等待完成或取消后重试。",
  sync_cancelled: "同步已取消。",
  backup_roots_required: "未选中可用的备份目录。请至少勾选一个已挂载的素材目录后重试。",
  restore_path_required: "请先选择独立的恢复目录。",
  exchange_path_required: "请先配置专用交换目录和配对 ID。",
  remote_backup_empty: "当前库在云端没有可恢复的快照或媒体。请先在源设备完成备份。",
  sync_invalid_path: "同步目录、媒体类型或对象路径不符合安全限制，请检查目录配置。",
  sync_integrity: "同步数据校验失败。请检查两端文件，不要强制覆盖。",
  snapshot_integrity: "云端快照或提交标记完整性校验失败。",
  snapshot_version_unsupported: "当前 ClipEX 不支持该快照版本，请检查应用版本。",
  snapshot_future_clock: "快照时间超前，请检查同步设备的系统时钟。",
  snapshot_wrong_library: "此快照不属于当前资料库，未应用。",
  snapshot_local_io: "无法读写快照暂存或冲突归档，请检查磁盘空间和目录访问权限。",
  snapshot_database_busy: "本地资料库暂时被占用，请等待其他资料库操作结束后重试。",
  snapshot_database_read_failed: "无法读取本地资料库记录。请先保留原库，再检查资料库状态。",
  snapshot_database_apply_failed: "此快照未能提交到本地资料库，请检查资料库状态和磁盘空间。",
  snapshot_export_data_invalid: "本地快照数据未通过格式校验，未发布。请提供下方错误码，不要发送资料库内容。",
  snapshot_apply_data_invalid: "此快照的格式或合并记录未通过校验，未应用此快照。",
  snapshot_size_limit: "元数据快照超出 64 MiB 上限，未完成此快照操作。",
  snapshot_record_limit: "元数据快照超出 25 万条记录上限，未完成此快照操作。",
  sync_local_io: "无法读写本地同步数据，请检查磁盘空间和访问权限。",
  database_error: "无法处理本地资料库，请检查磁盘空间和访问权限。",
  database_busy: "本地资料库正在使用，请稍后重试。",
  metadata_sync_failed: "无法导出或应用资料库快照，请检查本地资料库和磁盘空间。",
  conflict_read_failed: "无法读取本地同步冲突记录，请检查本地资料库。",
  vault_unavailable: "无法使用 Windows 安全凭据存储，请确认以原 Windows 用户运行。",
  proxy_system_invalid: "无法使用 Windows 系统代理，请检查 Windows 设置，或前往「设置 → 网络代理」改用手动代理。",
  oauth_client_required: "请先保存 Google 桌面 OAuth 客户端配置。",
  oauth_client_rejected: "Google 拒绝了此 OAuth 客户端，请核对桌面客户端配置后重新连接。",
  oauth_request_rejected: "Google 拒绝了授权请求，请检查 OAuth 应用设置。",
  oauth_response_invalid: "Google 授权服务的响应无法识别，请检查网络和代理后重试。",
  oauth_browser_failed: "无法打开系统浏览器，请检查默认浏览器设置。",
  oauth_failed: "无法完成 Google 授权，请检查客户端配置后重试。",
  oauth_reauthorize: "Google 授权已过期、撤销或失效，请重新连接 Google 账号。",
  oauth_network: "无法连接 Google 授权服务。请确认网络可用、代理正在运行。",
  oauth_network_timeout: "连接 Google 授权服务超时。请检查网络及「设置 → 网络代理」中的配置后重试。",
  oauth_proxy_auth: "代理拒绝了授权请求（407）。请检查代理的认证设置。",
  sync_not_connected: "请先连接或重新授权 Google 账号。",
  drive_proxy_auth: "代理拒绝了 Drive 请求（407）。请检查代理的认证设置。",
  drive_network: "无法连接 Google Drive。请确认网络可用、代理正在运行。",
  drive_timeout: "Google Drive 请求超时，请检查网络及「设置 → 网络代理」中的配置后重试。",
  drive_api_disabled: "Google Drive API 未启用（403）。请在 OAuth 客户端所属的 Google Cloud 项目启用 Google Drive API。",
  drive_scope_insufficient: "Google Drive 授权范围不足（403）。请重新连接账号并允许备份权限。",
  drive_permission_denied: "Google Drive 拒绝访问（403）。请检查账号权限或组织策略。",
  drive_rate_limited: "Google Drive 请求频率受限，请稍后重试。",
  drive_quota_exceeded: "Google Drive 配额不足，请检查云端存储或项目配额。",
  drive_request_rejected: "Google Drive 拒绝了备份目录查询，请检查目录设置。",
  drive_response_invalid: "Google Drive 返回的目录数据无效，请检查代理后重试。",
  drive_root_search_incomplete: "未能完整确认云端目录是否唯一，ClipEX 未创建目录。请稍后重试。",
  drive_root_ambiguous: "云端存在多个同名备份目录，请改用唯一名称。",
  drive_root_unavailable: "当前无法查找云端备份目录，请稍后重试。",
  drive_root_create_failed: "未能创建云端备份目录。请检查 Google Drive 是否允许创建文件夹，再重试。",
  rclone_config_failed: "无法准备或保存 Rclone 临时配置，请检查本地写入权限与磁盘空间。",
  rclone_exec_failed: "Rclone 命令未完成。请根据失败阶段检查连接、目录和磁盘空间。",
  rclone_start_failed: "无法启动 Rclone。请检查程序是否可执行，或是否被 Windows 安全策略拦截。",
  rclone_wait_failed: "无法获取 Rclone 退出状态。请重试并检查是否有程序中断了同步进程。",
  rclone_output_failed: "无法读取或暂存 Rclone 输出。请检查本地磁盘空间和写入权限。",
  rclone_remote_missing: "Rclone 未找到源或目标目录。请根据失败阶段检查对应目录。",
  rclone_exit_uncategorized: "Rclone 报告未分类错误。仅凭此退出码不能确定原因。",
  rclone_exit_usage: "Rclone 拒绝了调用参数。请检查 ClipEX 与 Rclone 的版本是否匹配。",
  rclone_exit_file_missing: "Rclone 未找到源或目标文件。请检查文件是否已移动或删除。",
  rclone_exit_temporary: "Rclone 报告可重试的临时错误。请检查连接或代理，稍后重试。",
  rclone_exit_no_retry: "Rclone 报告不应自动重试的错误。请先核对权限及两端文件，不要强制覆盖。",
  rclone_exit_fatal: "Rclone 报告不能通过重试解决的错误。请核对权限及同步设置。",
  rclone_exit_transfer_limit: "Rclone 报告达到传输量上限。",
  rclone_exit_no_transfer: "Rclone 报告未发生传输。ClipEX 未将本次操作视为已完成。",
  rclone_exit_duration_limit: "Rclone 报告达到传输时长上限。",
  rclone_exit_unknown: "Rclone 返回未识别的退出状态，无法进一步分类。",
}));

// Fixed allowlist: never extract a number or a message from child output or IPC text.
const rcloneExitNumbers = new Map<string, number>([
  ["rclone_exit_uncategorized", 1],
  ["rclone_exit_usage", 2],
  ["rclone_remote_missing", 3],
  ["rclone_exit_file_missing", 4],
  ["rclone_exit_temporary", 5],
  ["rclone_exit_no_retry", 6],
  ["rclone_exit_fatal", 7],
  ["rclone_exit_transfer_limit", 8],
  ["rclone_exit_no_transfer", 9],
  ["rclone_exit_duration_limit", 10],
]);

function allowedErrorCode(error: unknown): string | null {
  if (typeof error !== "object" || error === null || !("code" in error)) return null;
  const code = error.code;
  return typeof code === "string" && errors.has(code) ? code : null;
}

export function syncErrorText(error: unknown): string {
  const code = allowedErrorCode(error);
  if (code === REMOTE_ROOT_MISSING) {
    const message = typeof error === "object" && error !== null && "message" in error ? error.message : null;
    const title = typeof message === "string" && remoteMissingTitles.has(message) ? message : remoteMissingTitle;
    return `${title} Drive 返回 404：当前授权无法访问，或目录不存在。\n${remoteMissingGuidance}`;
  }
  return (code && errors.get(code)) || "操作未完成。请核对连接、同步目录及代理设置后重试。";
}

export function syncErrorDetail(error: unknown, phase: SyncPhase | null | undefined): string {
  const label = phase && Object.prototype.hasOwnProperty.call(syncPhaseText, phase) ? syncPhaseText[phase] : "未知";
  const code = allowedErrorCode(error) ?? "sync_unknown";
  const exit = rcloneExitNumbers.get(code);
  const diagnostic = exit === undefined ? "" : ` | Rclone 退出码: ${exit}`;
  return `${syncErrorText(error)} [阶段: ${label} | 错误码: ${code}${diagnostic}]`;
}

export function syncTime(timestamp: number | null): string {
  if (timestamp === null) return "尚无记录";
  const date = new Date(timestamp);
  return Number.isFinite(date.valueOf()) ? date.toLocaleString() : "时间未知";
}

export function maskedAccount(email: string | null): string | null {
  if (!email) return null;
  const [name, domain] = email.split("@");
  return name && domain ? `${[...name][0]}•••@${domain}` : "已隐藏";
}
