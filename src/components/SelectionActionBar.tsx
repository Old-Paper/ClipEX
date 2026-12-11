// 职责：多选 2 项及以上素材时在网格底部浮出紧凑批量操作条（星级、标签、授权、回收站、取消）。
// 输入：选中 ID 列表、可标版权 ID 列表及既有编辑/回收回调。
// 输出：纯暗色不透明浮条（无 backdrop-blur），不额外占用 GPU 合成层。
import { Layers, ShieldCheck, Tag, Trash2, X } from "lucide-react";
import { useState } from "react";
import { COPYRIGHT_LABELS, COPYRIGHT_STATUSES } from "../lib/copyrightStatus";
import { confirmTrashAction } from "../lib/trashPrompt";
import type { CopyrightStatus } from "../types/generated/CopyrightStatus";
import { RatingStars } from "./RatingStars";

interface Props {
  ids: string[];
  copyrightIds: string[];
  savingCopyright: boolean;
  onRate: (ids: readonly string[], rating: number) => Promise<void>;
  onFocusTag: () => boolean;
  onSetCopyright: (ids: readonly string[], status: CopyrightStatus | null) => Promise<void>;
  onTrash: (ids: string[]) => Promise<unknown>;
  onCancel: () => void;
}

export function SelectionActionBar({
  ids, copyrightIds, savingCopyright, onRate, onFocusTag, onSetCopyright, onTrash, onCancel,
}: Props) {
  const [rightsOpen, setRightsOpen] = useState(false);
  const [trashing, setTrashing] = useState(false);
  if (ids.length < 2) return null;

  const btn = "inline-flex h-7 items-center gap-1.5 rounded-ctl px-2 text-[12px] text-zinc-200 hover:bg-white/[0.08] hover:text-white active:scale-[.97] disabled:opacity-40";

  async function handleTrash() {
    if (trashing) return;
    if (!await confirmTrashAction(`将 ${ids.length} 项移入回收站？`)) return;
    setTrashing(true);
    try { await onTrash([...ids]); }
    finally { setTrashing(false); }
  }

  return (
    <div
      role="toolbar"
      aria-label="多选批量操作"
      data-selection-action-bar
      className="pointer-events-none absolute inset-x-0 bottom-9 z-30 flex justify-center px-3"
    >
      <div className="pointer-events-auto relative flex animate-rise-in flex-wrap items-center gap-1.5 rounded-[10px] border border-line-strong bg-ink-3 px-2.5 py-1.5 text-[12px] text-zinc-200 shadow-float">
        <span className="inline-flex items-center gap-1.5 pr-1 text-fg-muted">
          <Layers size={13} className="text-sky-300" aria-hidden="true" />
          已选 <strong className="font-semibold tabular-nums text-fg">{ids.length}</strong> 项
        </span>
        <span aria-hidden="true" className="h-4 w-px bg-line-strong" />
        <div className="flex items-center px-0.5" title="批量评分（0–5）">
          <RatingStars rating={null} onRate={(rating) => void onRate(ids, rating)} />
        </div>
        <span aria-hidden="true" className="h-4 w-px bg-line-strong" />
        <button type="button" className={btn} onClick={() => onFocusTag()} title="批量打标签（T）">
          <Tag size={13} aria-hidden="true" /> 标签
        </button>
        {copyrightIds.length > 0 && (
          <div className="relative" onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) setRightsOpen(false); }}>
            <button
              type="button"
              disabled={savingCopyright}
              aria-expanded={rightsOpen}
              className={btn}
              onClick={() => setRightsOpen((v) => !v)}
            >
              <ShieldCheck size={13} aria-hidden="true" /> 版权
            </button>
            {rightsOpen && (
              <div
                role="menu"
                className="absolute bottom-full left-0 mb-2 w-48 rounded-card border border-line-strong bg-ink-2 p-1 shadow-dialog"
              >
                {COPYRIGHT_STATUSES.map((status) => (
                  <button
                    key={status}
                    type="button"
                    role="menuitem"
                    className="flex h-7 w-full items-center gap-2 rounded-[5px] px-2 text-left text-[12px] text-zinc-200 hover:bg-white/[0.08] hover:text-white"
                    onClick={() => {
                      setRightsOpen(false);
                      void onSetCopyright(copyrightIds, status);
                    }}
                  >
                    <span className="size-2 shrink-0 rounded-full" style={{ background: COPYRIGHT_LABELS[status].color }} aria-hidden="true" />
                    <span className="truncate">{COPYRIGHT_LABELS[status].label}</span>
                  </button>
                ))}
                <button
                  type="button"
                  role="menuitem"
                  className="mt-1 flex h-7 w-full items-center border-t border-line px-2 pt-1 text-left text-[11.5px] text-fg-muted hover:bg-white/[0.06] hover:text-zinc-100"
                  onClick={() => {
                    setRightsOpen(false);
                    void onSetCopyright(copyrightIds, null);
                  }}
                >
                  清除手动版权标识
                </button>
              </div>
            )}
          </div>
        )}
        <button
          type="button"
          disabled={trashing}
          className="inline-flex h-7 items-center gap-1.5 rounded-ctl px-2 text-[12px] text-rose-300 hover:bg-rose-500/15 hover:text-rose-200 active:scale-[.97] disabled:opacity-40"
          onClick={() => void handleTrash()}
          title="移入回收站（Delete）"
        >
          <Trash2 size={13} aria-hidden="true" /> 回收站
        </button>
        <span aria-hidden="true" className="h-4 w-px bg-line-strong" />
        <button
          type="button"
          aria-label="取消多选"
          title="取消多选（Esc）"
          onClick={onCancel}
          className="grid size-7 place-items-center rounded-ctl text-fg-muted hover:bg-white/[0.08] hover:text-zinc-100 active:scale-[.94]"
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
