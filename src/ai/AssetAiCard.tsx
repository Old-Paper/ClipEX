// 职责：渲染当前单选素材的洞察、显式识别和标签采纳。
// 输入：素材作用域、索引刷新标记及现有标签。
// 输出：本地建议视图与显式写入；不修改手写备注。
import { Sparkles } from "lucide-react";
import { useState } from "react";
import type { ScopeReader } from "../lib/workspaceTabs";
import { useAssetAi } from "./useAssetAi";
import { aiErrorText, suggestionChips } from "./uiRules.mjs";

const button = "rounded border border-white/10 px-2 py-1 text-[11px] text-zinc-200 hover:bg-white/[0.08] disabled:opacity-40";
const chip = "max-w-full break-words rounded border border-sky-300/20 bg-sky-400/[0.08] px-1.5 py-0.5 text-left text-sky-200 hover:bg-sky-400/20 disabled:opacity-50";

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
    <section data-testid="ai-card" aria-label="AI 洞察" className="mt-3 rounded border border-white/[0.08] bg-black/10 p-2 text-[11px] text-zinc-300">
      <h4 className="flex items-center gap-1.5 font-medium text-zinc-100"><Sparkles size={13} className="text-zinc-500" aria-hidden /> AI 洞察</h4>
      <p data-testid="ai-status" role="status" className="mt-1 text-zinc-400">
        {config ? "已关闭 · 去设置开启" : "正在读取设置…"}
      </p>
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
      <h5 className="text-zinc-400">{label}</h5>
      <div className="flex flex-wrap gap-1">{words.map((word) => (
        <button key={word} type="button" data-testid={`ai-${kind}`} disabled={!canAdopt || tags.includes(word) || !!value?.stale}
          aria-label={tags.includes(word) ? `已添加标签：${word}` : `添加为标签：${word}`} className={chip}
          onKeyDown={(event) => { if (event.key === " ") event.stopPropagation(); }}
          onClick={() => void onAdopt(word)}>{word}</button>
      ))}</div>
    </div>;
  }

  return (
    <section data-testid="ai-card" aria-label="AI 洞察" className="mt-3 space-y-2 rounded border border-white/[0.08] bg-black/10 p-2 text-[11px] text-zinc-300">
      <h4 className="flex items-center gap-1.5 font-medium text-zinc-100"><Sparkles size={13} className="text-sky-300" aria-hidden /> AI 洞察</h4>
      <p data-testid="ai-status" role="status" className="text-zinc-400">{status}</p>
      {value?.stale && <p data-testid="ai-stale" className="text-amber-200">素材已更新，可重新识别</p>}
      {value?.status === "ready" && <div data-testid="ai-result" className="space-y-2 break-words">
        {value.asset_category && <p data-testid="ai-category"><span className="text-zinc-400">类别：</span>{value.asset_category}</p>}
        {value.summary && <p data-testid="ai-summary" className="whitespace-pre-wrap">{value.summary}</p>}
        {group("情绪", "mood", value.moods)}
        {group("关键词", "keyword", value.keywords)}
        {value.media_traits && <p><span className="text-zinc-400">素材特征：</span>{value.media_traits}</p>}
        <p className="text-zinc-500">来源：{value.provider_kind} · {value.model_id}</p>
      </div>}
      {!!value?.error_code && <p className="text-amber-200">{aiErrorText(value.error_code)}</p>}
      {result?.error && <p role="alert" className="text-red-300">{result.error} <button type="button" onClick={refresh} className="underline">重读</button></p>}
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
          <p className="w-full text-zinc-400">仅清除本地建议，不删除已采纳的标签。</p>
          <button type="button" data-testid="ai-clear-confirm" disabled={busy} className={button}
            onClick={() => { setConfirmClear(false); void run("clear"); }}>确认清除</button>
          <button type="button" className={button} onClick={() => setConfirmClear(false)}>返回</button>
        </>}
      </div>
    </section>
  );
}
