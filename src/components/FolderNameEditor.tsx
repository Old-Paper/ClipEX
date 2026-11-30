// 职责：提供新建和重命名共用的就地输入，并保护输入法提交。
// 输入：编辑类型、初始名称、提交与取消回调。
// 输出：聚焦选中文字的输入框、校验错误和单次异步提交。
import { Check, FolderPlus, X } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { errorText } from "../api/ipc";
import { composingKey, invalidFolderName } from "../lib/folderSidebar";
import { notify } from "../lib/notice";

interface Props {
  kind: "create" | "rename";
  initial: string;
  onSave: (name: string) => Promise<unknown>;
  onDone: () => void;
  onCancel: () => void;
}

export function FolderNameEditor({ kind, initial, onSave, onDone, onCancel }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const pending = useRef(false);
  const [name, setName] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const label = kind === "create" ? "新建文件夹" : "重命名文件夹";

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending.current || composing.current) return;
    if (kind === "rename" && name === initial) {
      onDone();
      return;
    }
    const invalid = invalidFolderName(name);
    if (invalid) {
      setError(invalid);
      notify(invalid, "error");
      input.current?.focus();
      return;
    }
    pending.current = true;
    setBusy(true);
    setError(null);
    try {
      await onSave(name);
      onDone();
    } catch (failure) {
      const detail = errorText(failure);
      setError(detail);
      notify(`${label}失败：${detail}`, "error");
      input.current?.focus();
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  return (
    <form className="folder-name-editor" onSubmit={(e) => void submit(e)}>
      {kind === "create" && <FolderPlus size={13} className="shrink-0 text-sky-300" />}
      <input
        ref={input}
        data-testid="folder-name"
        aria-label={label}
        aria-invalid={!!error}
        title={error ?? label}
        placeholder="文件夹名称"
        value={name}
        readOnly={busy}
        onChange={(e) => { setName(e.target.value); setError(null); }}
        onCompositionStart={() => { composing.current = true; }}
        onCompositionEnd={() => { composing.current = false; }}
        onKeyDown={(e) => {
          if (e.key !== "Escape" && e.key !== "Enter") return;
          e.stopPropagation();
          if (composingKey(e.nativeEvent) || composing.current) return;
          e.preventDefault();
          if (e.key === "Escape" && !pending.current) onCancel();
          else if (e.key === "Enter") e.currentTarget.form?.requestSubmit();
        }}
      />
      <button type="submit" aria-label="确定" title="确定" disabled={busy}><Check size={13} /></button>
      <button type="button" aria-label="取消" title="取消" disabled={busy} onClick={onCancel}><X size={13} /></button>
    </form>
  );
}
