// 职责：展示多选数量与批量星级、追加/移除标签入口。
// 输入：已选择 ID、标签摘要及更新、取消多选回调。
// 输出：按 IPC 上限分块的标签修改与成功/部分失败通知。
import { useState } from "react";
import { errorText } from "../api/ipc";
import { useUndo } from '../hooks/useUndoRedo';
import { editWithHistory } from '../lib/editHistory';
import { notify } from "../lib/notice";
import type { TagSummary } from "../types/generated/TagSummary";
import { RatingStars } from "./RatingStars";
import { TagInput } from "./TagInput";

export function BatchInspector({ ids, tags, onRate, onCancel, onChanged }: {
  ids: string[];
  tags: TagSummary[];
  onRate: (ids: readonly string[], rating: number) => Promise<void>;
  onCancel: () => void;
  onChanged: () => void;
}) {
  const history = useUndo();
  const [busy, setBusy] = useState(false);
  async function update(tag: string, remove: boolean) {
    if (busy || !history) return;
    const scope = history.at();
    setBusy(true);
    try {
      const count = await editWithHistory(history, ids, {
        field: "tags", add: remove ? [] : [tag], remove: remove ? [tag] : [],
      });
      if (history.at() === scope) notify(`已更新 ${count} 项标签`);
    } catch (error) {
      if (history.at() === scope) notify(`批量标签操作未全部完成：${errorText(error)}`, "error");
    } finally {
      if (history.at() === scope) onChanged();
      setBusy(false);
    }
  }
  return (
    <div className="min-h-0 flex-1 space-y-3 overflow-auto px-3 py-2.5" data-testid="batch-inspector">
      <div className="flex items-center justify-between gap-1 text-[12px] text-zinc-200">
        <span>已选 {ids.length} 项</span>
        <button type="button" onClick={onCancel} className="rounded px-1 py-0.5 text-[11px] text-sky-300 hover:bg-white/[0.06]">取消多选</button>
      </div>
      <section aria-label="批量星级">
        <h3 className="text-[11px] text-zinc-300">批量打星</h3>
        <RatingStars rating={null} onRate={(rating) => void onRate(ids, rating)} />
      </section>
      <section aria-label="批量标签" className="space-y-2 border-t border-white/[0.07] pt-2.5">
        <div><h3 className="text-[11px] text-zinc-300">追加标签</h3>
          <TagInput tags={tags} label="批量追加标签" disabled={busy} onSubmit={(tag) => void update(tag, false)} /></div>
        <div><h3 className="text-[11px] text-zinc-300">移除标签</h3>
          <TagInput tags={tags} label="批量移除标签" disabled={busy} onSubmit={(tag) => void update(tag, true)} /></div>
      </section>
    </div>
  );
}
