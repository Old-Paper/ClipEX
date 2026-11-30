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
    <div className="relative mt-1" onBlur={(e) => {
      if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false);
    }}>
      <div className="flex rounded border border-white/[0.09] bg-black/15 focus-within:border-sky-500/60">
        <input data-asset-tag-input value={input} aria-label={label} placeholder="例如：特效/火焰" disabled={disabled}
          onFocus={() => setFocused(true)} onChange={(e) => setInput(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Escape") setFocused(false);
            if (e.key === "Enter") { e.preventDefault(); submit(text); }
          }} className="min-w-0 flex-1 bg-transparent px-2 py-1 text-[11px] outline-none" />
        <button type="button" aria-label={`确认${label}`} disabled={!text || disabled} onClick={() => submit(text)}
          className="px-1.5 text-sky-300 hover:text-sky-100 disabled:opacity-35"><Plus size={13} /></button>
      </div>
      {!!candidates.length && (
        <div className="absolute inset-x-0 top-full z-10 mt-0.5 rounded border border-white/10 bg-[#232328] p-0.5 shadow-lg">
          {candidates.map(({ tag }) => <button key={tag} type="button" onClick={() => submit(tag)}
            className="block w-full truncate rounded px-2 py-1 text-left text-[11px] hover:bg-white/[0.08]">{tag}</button>)}
        </div>
      )}
    </div>
  );
}
