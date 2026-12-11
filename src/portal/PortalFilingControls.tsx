// 职责：显示和逐类清除当前素材库的归档目录记忆。
// 输入：已验证的根级目录记忆、站点偏好和挂载库。
// 输出：可展开的工具栏设置、同类目录名称和明确的未分类回退提示。
import { useState } from "react";
import { Folder, X } from "lucide-react";
import type { PortalContentKind } from "../types/generated/PortalContentKind";
import type { RootInfo } from "../types/generated/RootInfo";
import { destinationName } from "./PortalDestinationPicker";
import type { PortalWorkspace } from "./usePortalWorkspace";

export const KIND_NAMES: Record<PortalContentKind, string> = {
  sfx: "音效", music: "音乐", video: "视频", image: "图片", other: "其他",
};
const KINDS = Object.keys(KIND_NAMES) as PortalContentKind[];

export function PortalFilingControls({ workspace, roots }: { workspace: PortalWorkspace; roots: RootInfo[] }) {
  const { directoryMemory, memoryError, routingRootId, clearMemory } = workspace;
  const [clearing, setClearing] = useState<PortalContentKind | null>(null);
  const display = (rel_dir: string) => routingRootId ? destinationName(roots, { root_id: routingRootId, rel_dir }) : "请先选择素材库";
  return (
    <div data-portal-directory-memory className="mt-1.5 flex shrink-0 flex-wrap gap-x-5 gap-y-2 rounded-ctl border border-line bg-ink-1/70 px-3 py-2.5 text-[12px]">
      <div className="grid w-[min(25rem,100%)] gap-1">
        <p className="flex items-center gap-1.5 text-fg-muted"><Folder size={13} className="shrink-0 text-sky-300" />{display("")}：各类最近归档目录</p>
        {memoryError && <p role="alert" className="text-red-200">{memoryError}</p>}
        {KINDS.map((kind) => {
          const memory = directoryMemory?.find((entry) => entry.kind === kind);
          return (
            <div key={kind} data-portal-memory-kind={kind} className="flex min-w-0 items-center gap-2">
              <span className="w-9 shrink-0 text-zinc-300">{KIND_NAMES[kind]}</span>
              <span className="flex-1 truncate text-fg-muted" title={memory ? display(memory.rel_dir) : undefined}>
                {memory ? display(memory.rel_dir) : !routingRootId || memoryError ? "无可用目录" : directoryMemory ? "未记忆 → 未分类" : "读取中…"}
              </span>
              <button type="button" data-portal-clear-memory={kind} aria-label={`清除${KIND_NAMES[kind]}目录记忆`}
                disabled={!memory || clearing !== null} onClick={() => {
                  setClearing(kind);
                  void clearMemory(kind).finally(() => setClearing(null));
                }} className="grid size-6 place-items-center rounded-[5px] text-fg-faint hover:bg-white/[0.07] hover:text-zinc-100 disabled:opacity-30 disabled:hover:bg-transparent"><X size={13} /></button>
            </div>
          );
        })}
      </div>
      <div className="grid content-start gap-1.5 text-fg-muted">
        <p>无可用的记忆目录时，下载会存入当前库的「未分类」。</p>
        <p>手动选择目录并归档成功后，才会更新对应素材类型的记忆。</p>
      </div>
    </div>
  );
}
