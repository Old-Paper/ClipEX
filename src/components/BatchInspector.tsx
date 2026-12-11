// 职责：展示多选数量与批量星级、追加/移除标签入口。
// 输入：已选择 ID、标签摘要及更新、取消多选回调。
// 输出：按 IPC 上限分块的标签修改与成功/部分失败通知。
import { Layers } from "lucide-react";
import { useState } from "react";
import { errorText } from "../api/ipc";
import { useUndo } from '../hooks/useUndoRedo';
import { editWithHistory } from '../lib/editHistory';
import { notify } from "../lib/notice";
import type { TagSummary } from "../types/generated/TagSummary";
import { RatingStars } from "./RatingStars";
import { TagInput } from "./TagInput";

const LABEL = "text-[11px] font-medium tracking-wide text-fg-faint";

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
    <div className="min-h-0 flex-1 animate-fade-in space-y-3 overflow-auto px-3 py-3" data-testid="batch-inspector">
      <div className="flex items-center gap-2.5 rounded-card border border-line bg-ink-2 py-2 pl-2 pr-1.5">
        <span className="grid size-8 shrink-0 place-items-center rounded-ctl bg-accent-soft text-sky-300">
          <Layers size={15} strokeWidth={1.7} aria-hidden="true" />
        </span>
        <span className="min-w-0 flex-1 text-[12px] text-fg-muted">已选 <span className="text-[15px] font-semibold tabular-nums text-fg">{ids.length}</span> 项</span>
        <button type="button" onClick={onCancel} className="h-7 shrink-0 rounded-ctl px-1.5 text-[11px] text-sky-300 hover:bg-white/[0.06] hover:text-sky-200 active:scale-[.97]">取消多选</button>
      </div>
      <section aria-label="批量星级" className="space-y-1.5 border-t border-line pt-3">
        <h3 className={LABEL}>批量打星</h3>
        <RatingStars rating={null} onRate={(rating) => void onRate(ids, rating)} />
      </section>
      <section aria-label="批量标签" className="space-y-3 border-t border-line pt-3">
        <div><h3 className={LABEL}>追加标签</h3>
          <TagInput tags={tags} label="批量追加标签" disabled={busy} onSubmit={(tag) => void update(tag, false)} /></div>
        <div><h3 className={LABEL}>移除标签</h3>
          <TagInput tags={tags} label="批量移除标签" disabled={busy} onSubmit={(tag) => void update(tag, true)} /></div>
      </section>
    </div>
  );
}
