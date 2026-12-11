// 职责：渲染当前单选素材的洞察、显式识别和标签采纳。
// 输入：素材作用域、索引刷新标记及现有标签。
// 输出：本地建议视图与显式写入；不修改手写备注。
import { Sparkles } from "lucide-react";
import { useState } from "react";
import type { ScopeReader } from "../lib/workspaceTabs";
import { useAssetAi } from "./useAssetAi";
import { aiErrorText, suggestionChips } from "./uiRules.mjs";

const button = "h-7 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-[11px] text-zinc-200 enabled:hover:border-line-hover enabled:hover:bg-white/[0.06] enabled:active:scale-[.97] disabled:opacity-40";
const chip = "max-w-full break-words rounded-full border border-line-strong px-2 py-0.5 text-left text-[11px] text-zinc-300 enabled:hover:border-sky-400/50 enabled:hover:bg-accent-soft enabled:hover:text-sky-100 enabled:active:scale-[.96] disabled:opacity-45";
const section = "mt-3 space-y-2 border-t border-line pt-3 text-[11px] text-zinc-300";
const header = "flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5";
const title = "flex items-center gap-1.5 text-[11px] font-medium tracking-wide text-fg-faint";

export function AssetAiCard({ id, scopeEpoch, readScope, reloadToken, tags, canAdopt, onAdopt }: {
  id: string;
  scopeEpoch: number;
  readScope: ScopeReader;
  reloadToken: number;
  tags: readonly string[];
  canAdopt: boolean;
  onAdopt: (word: string) => Promise<void>;
}) {
  const { config, queue, result, actionError, action, working, manual, refresh, run } = useAssetAi(id, scopeEpoch, readScope, reloadToken);
  const [confirmClear, setConfirmClear] = useState(false);
  if (!config?.enabled) return (
    <section data-testid="ai-card" aria-label="AI 洞察" className={section}>
      <div className={header}>
        <h4 className={title}><Sparkles size={12} className="text-zinc-600" aria-hidden /> AI 洞察</h4>
        <p data-testid="ai-status" role="status" className="text-fg-faint">
          {config ? "已关闭 · 去设置开启" : "正在读取设置…"}
        </p>
      </div>
    </section>
  );
  const value = result?.value;
  const active = queue?.active_asset_id === id;
  const busy = working || !!action || active;
  const status = active ? "识别处理中…" : manual ? "等候识别…"
    : result?.error ? "读取失败" : !result ? "正在读取…" : !value ? "尚无识别建议"
      : value.stale ? "建议已过期" : value.status === "unsupported" ? "此素材暂不支持识别" : value.status === "failed" ? "识别失败" : "识别完成";

  function group(label: string, kind: "mood" | "keyword", values: readonly string[]) {
    const words = suggestionChips(values);
    if (!words.length) return null;
    return <div className="space-y-1">
      <h5 className="text-fg-faint">{label}</h5>
      <div className="flex flex-wrap gap-1">{words.map((word) => (
        <button key={word} type="button" data-testid={`ai-${kind}`} disabled={!canAdopt || tags.includes(word) || !!value?.stale}
          aria-label={tags.includes(word) ? `已添加标签：${word}` : `添加为标签：${word}`} className={chip}
          onKeyDown={(event) => { if (event.key === " ") event.stopPropagation(); }}
          onClick={() => void onAdopt(word)}>{word}</button>
      ))}</div>
    </div>;
  }

  return (
    <section data-testid="ai-card" aria-label="AI 洞察" className={section}>
      <div className={header}>
        <h4 className={title}><Sparkles size={12} className="text-sky-300" aria-hidden /> AI 洞察</h4>
        <p data-testid="ai-status" role="status" className={active || manual ? "text-sky-300" : "text-fg-muted"}>{status}</p>
      </div>
      {value?.stale && <p data-testid="ai-stale" className="text-amber-200">素材已更新，可重新识别</p>}
      {value?.status === "ready" && <div data-testid="ai-result" className="space-y-2 break-words">
        {value.asset_category && <p data-testid="ai-category"><span className="text-fg-faint">类别：</span>{value.asset_category}</p>}
        {value.summary && <p data-testid="ai-summary" className="whitespace-pre-wrap leading-relaxed text-zinc-200">{value.summary}</p>}
        {group("情绪", "mood", value.moods)}
        {group("关键词", "keyword", value.keywords)}
        {value.media_traits && <p><span className="text-fg-faint">素材特征：</span>{value.media_traits}</p>}
        <p className="text-fg-faint">来源：{value.provider_kind} · {value.model_id}</p>
      </div>}
      {!!value?.error_code && <p className="text-amber-200">{aiErrorText(value.error_code)}</p>}
      {result?.error && <p role="alert" className="text-red-300">{result.error} <button type="button" onClick={refresh} className="underline underline-offset-2 hover:text-red-200">重读</button></p>}
      {actionError && <p role="alert" className="text-red-300">{actionError}</p>}
      <div className="flex flex-wrap gap-1.5" onKeyDown={(event) => { if (event.key === " ") event.stopPropagation(); }}>
        {!confirmClear && <>
          <button type="button" data-testid="ai-recognize" disabled={busy || manual || !result} className={button}
            title="向设置中的 AI 服务发送缩略图或允许的音频片段" onClick={() => void run("recognize")}>
            {value?.stale || value?.status === "ready" ? "重新识别" : value ? "重试识别" : "AI 识别"}
          </button>
          {value && <button type="button" data-testid="ai-clear" disabled={busy} className={button}
            onClick={() => setConfirmClear(true)}>清除建议</button>}
        </>}
        {confirmClear && <>
          <p className="w-full text-fg-muted">仅清除本地建议，不删除已采纳的标签。</p>
          <button type="button" data-testid="ai-clear-confirm" disabled={busy} className={button}
            onClick={() => { setConfirmClear(false); void run("clear"); }}>确认清除</button>
          <button type="button" className={button} onClick={() => setConfirmClear(false)}>返回</button>
        </>}
      </div>
    </section>
  );
}
