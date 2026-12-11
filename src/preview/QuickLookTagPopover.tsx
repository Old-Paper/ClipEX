// 职责：QuickLook 全屏预览顶栏内的轻量打标签弹层（T 键开关），不退出预览即可快速加标。
// 输入：当前预览素材 ID、已有标签建议列表与标签变更回调。
// 输出：带 Esc 拦截的迷你输入弹层，复用 editWithHistory 写入并支持 Ctrl+Z 撤销。
import { Tag, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { errorText } from "../api/ipc";
import { TagInput } from "../components/TagInput";
import { useUndo } from "../hooks/useUndoRedo";
import { editWithHistory } from "../lib/editHistory";
import { notify } from "../lib/notice";
import type { TagSummary } from "../types/generated/TagSummary";

export function QuickLookTagPopover({ assetId, tags, onChanged }: {
  assetId: string;
  tags: TagSummary[];
  onChanged: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const boxRef = useRef<HTMLDivElement>(null);
  const history = useUndo();

  useEffect(() => {
    const onToggle = () => setOpen((v) => !v);
    window.addEventListener("clipex:quicklook-tag", onToggle);
    return () => window.removeEventListener("clipex:quicklook-tag", onToggle);
  }, []);

  useEffect(() => {
    if (!open) return;
    requestAnimationFrame(() => boxRef.current?.querySelector<HTMLInputElement>("input")?.focus());
  }, [open, assetId]);

  async function addTag(tag: string) {
    if (busy || !history) return;
    const scope = history.at();
    setBusy(true);
    try {
      await editWithHistory(history, [assetId], { field: "tags", add: [tag], remove: [] });
      if (history.at() === scope) {
        notify(`已添加标签 #${tag}`, "success", 1600);
        onChanged();
      }
    } catch (error) {
      if (history.at() === scope) notify(`添加标签失败：${errorText(error)}`, "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div
      ref={boxRef}
      className="relative"
      onKeyDown={(e) => {
        if (open && e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          setOpen(false);
        }
      }}
    >
      <button
        type="button"
        title="快速打标签（T）"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className={`inline-flex h-7 items-center gap-1.5 rounded-ctl px-2 text-[12px] active:scale-[.97] ${
          open ? "bg-accent-soft text-sky-100" : "text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-100"
        }`}
      >
        <Tag size={13} aria-hidden="true" /> 标签
      </button>
      {open && (
        <div className="absolute right-0 top-full z-[75] mt-2 w-64 animate-pop-in rounded-card border border-line-strong bg-ink-2 p-2.5 shadow-dialog">
          <div className="mb-1.5 flex items-center justify-between text-[11px] text-fg-muted">
            <span>输入标签并回车（Esc 关闭）</span>
            <button
              type="button"
              aria-label="关闭标签输入"
              onClick={() => setOpen(false)}
              className="grid size-5 place-items-center rounded text-fg-faint hover:bg-white/[0.06] hover:text-zinc-200"
            >
              <X size={12} />
            </button>
          </div>
          <TagInput tags={tags} label="快速添加标签" disabled={busy} onSubmit={(tag) => void addTag(tag)} />
        </div>
      )}
    </div>
  );
}
