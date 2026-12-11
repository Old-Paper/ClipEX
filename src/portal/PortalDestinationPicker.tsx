// 职责：搜索已挂载库内目录、按需新建目录和选择归档目标。
// 输入：挂载根列表和具名根 ID／相对目录；不接收绝对目标路径。
// 输出：确认选择或复用现有目录创建 IPC 的结果。
import { useEffect, useState, type FormEvent } from "react";
import { createFolder, errorText, listFolders } from "../api/ipc";
import { baseName } from "../lib/media";
import type { FolderNode } from "../types/generated/FolderNode";
import type { PortalDestination } from "../types/generated/PortalDestination";
import type { RootInfo } from "../types/generated/RootInfo";
import { fuzzyIncludes } from "./preferences";

export function destinationName(roots: RootInfo[], destination: PortalDestination | null) {
  const root = roots.find((item) => item.root_id === destination?.root_id);
  if (!root || !destination) return "选择归档目录";
  return [baseName(root.display_path) || root.display_path, destination.rel_dir].filter(Boolean).join(" / ");
}

const FIELD = "h-7 min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2 text-zinc-200 outline-none hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)]";

export function PortalDestinationPicker({ roots, selected, createParent, onChoose, onCreate }: {
  roots: RootInfo[];
  selected: PortalDestination | null;
  createParent?: string;
  onChoose: (destination: PortalDestination) => void;
  onCreate: () => void;
}) {
  const [rootDraft, setRootDraft] = useState(selected?.root_id ?? "");
  const rootId = roots.some(({ root_id }) => root_id === rootDraft) ? rootDraft : roots[0]?.root_id ?? "";
  const [query, setQuery] = useState("");
  const [listing, setListing] = useState<{ rootId: string; nodes: FolderNode[]; error?: string } | null>(null);
  const [reload, setReload] = useState(0);
  const [name, setName] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  useEffect(() => {
    if (!rootId) return;
    let live = true;
    void listFolders(rootId).then((nodes) => { if (live) setListing({ rootId, nodes }); })
      .catch((error: unknown) => { if (live) setListing({ rootId, nodes: [], error: errorText(error) }); });
    return () => { live = false; };
  }, [rootId, reload]);

  const current = listing?.rootId === rootId ? listing : null;
  const matches = current?.nodes.filter(({ rel_dir }) => fuzzyIncludes(rel_dir, query)).slice(0, 100);
  const parent = selected?.root_id === rootId ? (createParent ?? selected.rel_dir) : "";
  async function makeFolder(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!rootId || creating || !name.trim()) return;
    setCreating(true);
    setCreateError(null);
    try {
      const output = await createFolder(rootId, parent, name.trim());
      setName("");
      setReload((revision) => revision + 1);
      onCreate();
      onChoose({ root_id: rootId, rel_dir: output.rel_path });
    } catch (error) { setCreateError(errorText(error)); }
    finally { setCreating(false); }
  }

  const folder = (rel_dir: string, label: string) => (
    <button key={rel_dir} type="button" data-portal-folder={rel_dir} title={label}
      aria-pressed={selected?.root_id === rootId && selected.rel_dir === rel_dir}
      onClick={() => onChoose({ root_id: rootId, rel_dir })}
      className="block w-full truncate rounded-[5px] px-2 py-1 text-left text-zinc-300 hover:bg-white/[0.07] hover:text-zinc-100 aria-pressed:bg-accent-soft aria-pressed:text-sky-100">
      {label}
    </button>
  );
  if (!roots.length) return <p className="text-fg-muted">请先挂载一个本地素材库。</p>;
  return (
    <div className="grid gap-1.5 text-[12px]">
      <select data-portal-root aria-label="目标素材库" className={FIELD} value={rootId} disabled={creating}
        onChange={(event) => { setRootDraft(event.target.value); setQuery(""); setName(""); setCreateError(null); }}>
        {roots.map(({ root_id, display_path }) => (
          <option key={root_id} value={root_id}>{baseName(display_path) || display_path}</option>
        ))}
      </select>
      <input data-portal-folder-search aria-label="模糊搜索目标目录" value={query} onChange={(event) => setQuery(event.target.value)}
        placeholder="模糊搜索目录" className={FIELD} />
      <div className="max-h-28 overflow-auto rounded-ctl border border-line bg-ink-0/60 p-0.5">
        {(!query.trim() || fuzzyIncludes("库根目录", query)) && folder("", "库根目录")}
        {matches?.map(({ rel_dir }) => folder(rel_dir, rel_dir))}
        {!current && <p role="status" className="px-2 py-1 text-fg-faint">正在读取目录…</p>}
        {current?.error && <p role="alert" className="px-2 py-1 text-red-200">{current.error}</p>}
        {current && !current.error && !matches?.length && query && <p className="px-2 py-1 text-fg-faint">没有匹配的子目录</p>}
      </div>
      <form className="flex gap-1" onSubmit={(event) => void makeFolder(event)}>
        <input aria-label="新目录名称" data-portal-new-folder-name value={name} maxLength={120}
          onChange={(event) => setName(event.target.value)} placeholder={parent ? `在 ${parent} 下新建` : "新建子目录"} className={`${FIELD} flex-1`} />
        <button type="submit" data-portal-create-folder disabled={!name.trim() || creating}
          className="h-7 shrink-0 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] disabled:opacity-40">新建目录</button>
      </form>
      {createError && <p role="alert" className="text-red-200">{createError}</p>}
    </div>
  );
}
