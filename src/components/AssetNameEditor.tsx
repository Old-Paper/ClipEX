// 职责：在素材原名称的位置显示同一主名编辑器。
// 输入：共享改名会话和放置位置；扩展名只读。
// 输出：主名全选，Enter/失焦保存、Esc 取消及中文错误。
import { useLayoutEffect, useRef, useState } from "react";
import { useAssetRenameContext, type RenamePlace } from "../hooks/useAssetRename";
import { splitAssetName } from "../lib/assetRename";

export function AssetNameEditor({ id, place }: { id: string; place: RenamePlace }) {
  const rename = useAssetRenameContext();
  const value = rename?.session;
  if (!rename || value?.assetId !== id || value.place !== place) return null;
  return <Editor key={value.serial} rename={rename} value={value} />;
}

function Editor({ rename, value }: {
  rename: NonNullable<ReturnType<typeof useAssetRenameContext>>;
  value: NonNullable<NonNullable<ReturnType<typeof useAssetRenameContext>>["session"]>;
}) {
  const { stem, extension } = splitAssetName(value.oldName);
  const [draft, setDraft] = useState(stem);
  const input = useRef<HTMLInputElement>(null);
  const errorId = `asset-rename-error-${value.serial}`;
  useLayoutEffect(() => { input.current?.focus(); input.current?.select(); }, []);
  const save = () => void rename.save(value, draft);
  return (
    <div className="relative min-w-0 text-[11px]" data-asset-rename
      onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.stopPropagation()}>
      <div className="flex h-[22px] items-center rounded-[4px] border border-sky-400/60 bg-ink-0 shadow-[0_0_0_3px_var(--color-accent-soft)]">
        <input ref={input} value={draft} readOnly={rename.busy} spellCheck={false}
          aria-label="素材文件主名" aria-invalid={!!rename.error} aria-describedby={rename.error ? errorId : undefined}
          className="min-w-0 flex-1 bg-transparent px-1.5 text-zinc-100 outline-none"
          onChange={(e) => setDraft(e.target.value)} onBlur={save}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); save(); }
            if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); rename.cancel(); }
          }} />
        {extension && <span className="max-w-[45%] truncate pr-1.5 text-fg-muted" title="原扩展名保持不变">{extension}</span>}
      </div>
      {rename.error && <p id={errorId} role="alert" title={rename.error} className="mt-0.5 truncate text-red-300">{rename.error}</p>}
    </div>
  );
}
