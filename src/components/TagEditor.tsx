// 职责：单选素材的标签胶囊删除与嵌套标签添加。
// 输入：当前素材标签、全局标签摘要与增删回调。
// 输出：标签编辑界面；手动和 AI 操作共用检查器的原子增删。
import { X } from "lucide-react";
import type { TagSummary } from "../types/generated/TagSummary";
import { TagInput } from "./TagInput";

export function TagEditor({ current, tags, busy, failure, onEdit }: {
  current: string[];
  tags: TagSummary[];
  busy: boolean;
  failure: string;
  onEdit: (add: string[], remove: string[]) => Promise<void>;
}) {
  return (
    <section aria-label="标签编辑">
      <h4 className="text-[11px] text-zinc-300">标签</h4>
      {!!current.length && <div className="mt-1 flex flex-wrap gap-1">
        {current.map((tag) => <span key={tag} title={tag} className="inline-flex max-w-full items-center gap-1 rounded bg-sky-500/10 px-1.5 py-0.5 text-[11px] text-sky-200">
          <span className="truncate">{tag}</span>
          <button type="button" aria-label={`移除标签 ${tag}`} disabled={busy}
            onClick={() => void onEdit([], [tag])} className="shrink-0 hover:text-white"><X size={11} /></button>
        </span>)}
      </div>}
      <TagInput tags={tags} exclude={current} disabled={busy} onSubmit={(tag) => {
        if (!current.includes(tag)) void onEdit([tag], []);
      }} />
      {failure && <p role="alert" className="mt-1 text-[11px] text-red-300">{failure}</p>}
    </section>
  );
}
