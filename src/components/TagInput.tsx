// 职责：输入嵌套标签并从已存在标签提供轻量候选。
// 输入：标签摘要、排除列表、禁用状态及提交回调。
// 输出：回车、按钮或候选点击提交规范化后的标签。
import { Plus } from "lucide-react";
import { useState } from "react";
import type { TagSummary } from "../types/generated/TagSummary";

export function TagInput({ tags, onSubmit, exclude = [], disabled = false, label = "添加标签" }: {
  tags: TagSummary[];
  onSubmit: (tag: string) => void;
  exclude?: string[];
  disabled?: boolean;
  label?: string;
}) {
  const [input, setInput] = useState("");
  const [focused, setFocused] = useState(false);
  const text = input.trim().normalize("NFC");
  const candidates = focused && text && !disabled
    ? tags.filter(({ tag }) => tag.includes(text) && !exclude.includes(tag)).slice(0, 5) : [];
  function submit(tag: string) {
    if (!tag || disabled) return;
    onSubmit(tag);
    setInput("");
  }
  return (
    <div className="relative mt-1.5" onBlur={(e) => {
      if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false);
    }}>
      <div className="flex h-7 items-center rounded-ctl border border-line-strong bg-ink-0 transition-[border-color,box-shadow] hover:border-line-hover focus-within:border-sky-400/60 focus-within:shadow-[0_0_0_3px_var(--color-accent-soft)]">
        <input data-asset-tag-input value={input} aria-label={label} placeholder="例如：特效/火焰" disabled={disabled}
          onFocus={() => setFocused(true)} onChange={(e) => setInput(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Escape") setFocused(false);
            if (e.key === "Enter") { e.preventDefault(); submit(text); }
          }} className="h-full min-w-0 flex-1 bg-transparent px-2.5 text-[12px] text-zinc-200 outline-none disabled:opacity-50" />
        <button type="button" aria-label={`确认${label}`} disabled={!text || disabled} onClick={() => submit(text)}
          className="mr-0.5 grid size-6 shrink-0 place-items-center rounded-[4px] text-sky-300 enabled:hover:bg-white/[0.06] enabled:hover:text-sky-100 enabled:active:scale-90 disabled:opacity-35"><Plus size={13} /></button>
      </div>
      {!!candidates.length && (
        <div className="absolute inset-x-0 top-full z-10 mt-1 origin-top animate-pop-in rounded-card bg-ink-3 p-1 shadow-float">
          {candidates.map(({ tag }) => <button key={tag} type="button" onClick={() => submit(tag)}
            className="block h-7 w-full truncate rounded-[5px] px-2 text-left text-[12px] leading-7 text-zinc-300 hover:bg-white/[0.07] hover:text-zinc-100">{tag}</button>)}
        </div>
      )}
    </div>
  );
}
