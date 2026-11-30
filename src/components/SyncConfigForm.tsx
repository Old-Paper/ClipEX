// 职责：编辑谷歌云盘同步模式、路径及只写 OAuth 凭据。
// 输入：脱敏配置视图、挂载根及类型化保存函数。
// 输出：只提交生成契约允许的配置；密钥不进入 React 状态或持久层。
import { useRef, useState, type FormEvent } from "react";
import { syncErrorText, syncModeText } from "../lib/syncText";
import type { RootInfo } from "../types/generated/RootInfo";
import type { SyncConfigUpdate } from "../types/generated/SyncConfigUpdate";
import type { SyncConfigView } from "../types/generated/SyncConfigView";
import type { SyncMode } from "../types/generated/SyncMode";

const modes: SyncMode[] = ["disabled", "backup", "idle_bisync"];
const inputClass = "h-8 w-full rounded border border-white/10 bg-[#18181b] px-2.5 text-zinc-100 outline-none focus:border-sky-500/60";

export function SyncConfigForm({ config, roots, locked, onBusy, onSave }: {
  config: SyncConfigView;
  roots: RootInfo[];
  locked: boolean;
  onBusy: (busy: boolean) => void;
  onSave: (update: SyncConfigUpdate) => Promise<SyncConfigView>;
}) {
  const [draft, setDraft] = useState(config);
  const [clear, setClear] = useState(false);
  const [feedback, setFeedback] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const pending = useRef(false);
  const secret = useRef<HTMLInputElement>(null);

  function edit(patch: Partial<SyncConfigView>) {
    setDraft((current) => ({ ...current, ...patch }));
    setFeedback("");
    setError("");
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending.current || locked) return;
    const input = secret.current;
    const replacingSecret = !clear && !!input?.value;
    const { has_client_secret: _, ...fields } = draft;
    const update: SyncConfigUpdate = {
      ...fields,
      remote_root: draft.remote_root.trim(),
      oauth_client_id: draft.oauth_client_id?.trim() || null,
      restore_dir: draft.restore_dir?.trim() || null,
      exchange_dir: draft.exchange_dir?.trim() || null,
      exchange_pair_id: draft.exchange_pair_id?.trim() || null,
      ...(clear ? { oauth_client_secret: "" } : replacingSecret ? { oauth_client_secret: input!.value } : {}),
    };
    // The IPC serializes the write immediately. Never retain a retry copy of the password.
    if (input) input.value = "";
    setClear(false);
    setFeedback("");
    setError("");
    pending.current = true;
    setSaving(true);
    onBusy(true);
    try {
      const result = onSave(update);
      delete update.oauth_client_secret;
      setDraft(await result);
      setFeedback("同步配置已保存。");
    } catch (reason) {
      setError(`${syncErrorText(reason)}${replacingSecret ? " 重试时请重新输入 Client Secret。" : ""}`);
    } finally {
      pending.current = false;
      setSaving(false);
      onBusy(false);
    }
  }

  return (
    <form onSubmit={(event) => void save(event)} className="space-y-3 rounded border border-white/[0.08] p-3">
      <h3 className="font-medium text-zinc-100">同步配置</h3>
      <p className="text-zinc-400">代理统一在「设置 → 网络代理」中设置。</p>
      <fieldset disabled={saving || locked} className="min-w-0 space-y-3 disabled:opacity-60">
        <fieldset className="space-y-1.5">
          <legend className="text-zinc-200">同步模式</legend>
          <div className="flex flex-wrap gap-x-4 gap-y-2">
            {modes.map((mode) => (
              <label key={mode} className="flex items-center gap-1.5">
                <input type="radio" name="sync-mode" checked={draft.mode === mode} value={mode}
                  onChange={() => edit({ mode })} className="accent-sky-500" />
                {syncModeText[mode]}{mode === "backup" && "（推荐）"}
              </label>
            ))}
          </div>
          <p className="text-zinc-500">双向同步只在人工核验过的工作状态下运行，不自动强制 resync。</p>
        </fieldset>
        <label className="block space-y-1">
          <span>云端备份目录名</span>
          <input className={inputClass} required placeholder="ClipEX_Backup" value={draft.remote_root}
            onChange={(event) => edit({ remote_root: event.currentTarget.value })} />
        </label>
        <fieldset className="space-y-2 border-t border-white/[0.08] pt-2">
          <legend className="pr-2 text-zinc-200">自托管桌面端 OAuth 凭据</legend>
          <label className="block space-y-1">
            <span>Client ID</span>
            <input className={inputClass} spellCheck={false} value={draft.oauth_client_id ?? ""}
              onChange={(event) => edit({ oauth_client_id: event.currentTarget.value })} />
          </label>
          <label className="block space-y-1">
            <span>Client Secret</span>
            <input ref={secret} className={inputClass} type="password" autoComplete="new-password" disabled={clear}
              placeholder={config.has_client_secret ? "已加密保存（留空保持不变）" : "仅写入，不回显"}
              onChange={() => { setFeedback(""); setError(""); }} />
          </label>
          {config.has_client_secret && (
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={clear} className="accent-sky-500" onChange={(event) => {
                if (secret.current) secret.current.value = "";
                setClear(event.currentTarget.checked);
                setFeedback("");
                setError("");
              }} /> 保存时清除已保存的 Client Secret
            </label>
          )}
        </fieldset>
        <details className="space-y-2 rounded border border-white/[0.08] p-2">
          <summary className="cursor-pointer text-zinc-200">备份范围与恢复 / 双向目录</summary>
          <p className="break-all text-zinc-500">库 ID：{config.library_id}</p>
          <fieldset className="space-y-1.5">
            <legend>允许备份的挂载根</legend>
            <p className="text-zinc-500">按本地原文件夹结构镜像备份；本地修改或删除的旧文件会自动归档至云端 <code>_历史回收/</code>，元数据单独存放在 <code>_ClipEX_Meta/</code>。</p>
            {!roots.length && <p className="text-zinc-500">请先在主界面挂载素材目录。</p>}
            {roots.map((root) => (
              <label key={root.root_id} className="flex items-start gap-2 break-all">
                <input type="checkbox" className="accent-sky-500" checked={draft.backup_root_ids.includes(root.root_id)}
                  onChange={(event) => edit({ backup_root_ids: event.currentTarget.checked
                    ? [...draft.backup_root_ids, root.root_id]
                    : draft.backup_root_ids.filter((id) => id !== root.root_id) })} />
                {root.display_path}
              </label>
            ))}
          </fieldset>
          <label className="block space-y-1">
            <span>独立恢复目录（不覆盖已有文件）</span>
            <input className={inputClass} value={draft.restore_dir ?? ""}
              onChange={(event) => edit({ restore_dir: event.currentTarget.value })} />
          </label>
          <label className="block space-y-1">
            <span>双向交换目录（独立于应用数据和素材原件）</span>
            <input className={inputClass} value={draft.exchange_dir ?? ""}
              onChange={(event) => edit({ exchange_dir: event.currentTarget.value })} />
          </label>
          <label className="block space-y-1">
            <span>交换对 ID（UUID；每对只指定一台执行设备）</span>
            <input className={inputClass} value={draft.exchange_pair_id ?? ""}
              onChange={(event) => edit({ exchange_pair_id: event.currentTarget.value })} />
          </label>
        </details>
      </fieldset>
      {error && <p role="alert" className="text-red-300">保存失败：{error}</p>}
      {feedback && <p role="status" className="text-emerald-300">{feedback}</p>}
      <button type="submit" disabled={saving || locked}
        className="rounded bg-sky-600 px-3 py-1.5 text-white hover:bg-sky-500 disabled:opacity-40">
        {saving ? "正在保存…" : "保存同步配置"}
      </button>
    </form>
  );
}
