// 职责：左栏提供目录排序、搜索、实体编辑和回收站入口，保留标签树。
// 输入：库范围、系统拖放目标、回收站状态和目录动作。
// 输出：选中目录/标签、本地编辑状态和一次性目录操作。
import { ChevronDown, FolderOpen, FolderPlus, FolderSearch, HardDriveDownload, LayoutGrid, Pencil, Search, Trash2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { errorText } from "../api/ipc";
import { useFolderDrag } from "../hooks/useFolderDrag";
import type { InboxDrop } from "../hooks/useInboxOrganizer";
import type { Library } from "../hooks/useLibrary";
import { getDragOwner } from "../lib/dragLock";
import { composingKey, hasBlockingPanel, sameFolder, type FolderActions, type FolderLocation, type FolderSort } from "../lib/folderSidebar";
import { baseName, isTypingTarget } from "../lib/media";
import { notify } from "../lib/notice";
import type { FolderNode } from "../types/generated/FolderNode";
import { FolderNameEditor } from "./FolderNameEditor";
import { FolderPopup, type FolderPopupItem } from "./FolderPopup";
import { FolderRow, FolderTree, type FolderEditView } from "./FolderTree";
import { TagSection } from "./TagSection";
import { portal } from "../portal/ipc";
import "./folderSidebar.css";

const NO_FOLDERS: FolderNode[] = [];
const SORTS: ReadonlyArray<{ value: FolderSort; label: string }> = [
  { value: "manual", label: "手动排序" },
  { value: "name", label: "按名称" },
  { value: "count", label: "按素材数" },
];

interface Props {
  lib: Library;
  popup: FolderMenuTarget | null;
  setPopup: (target: FolderMenuTarget | null) => void;
  dropTarget: FolderLocation | null;
  assetDrop: string | null;
  trashOpen: boolean;
  inboxDrop?: InboxDrop;
  onToggleTrash: () => void;
  onLeaveTrash: () => void;
  folderActions: FolderActions;
}

interface Edit {
  kind: FolderEditView["kind"];
  location: FolderLocation;
  initial: string;
}

export type FolderMenuTarget = { kind: "sort"; x: number; y: number }
  | { kind: "context"; x: number; y: number; location: FolderLocation; name: string };

export function Sidebar({ lib, popup, setPopup, dropTarget, assetDrop, trashOpen, inboxDrop, onToggleTrash, onLeaveTrash, folderActions }: Props) {
  const [collapsedRoots, setCollapsedRoots] = useState<ReadonlySet<string>>(() => new Set());
  const [sort, setSort] = useState<FolderSort>("manual");
  const [searchOpen, setSearchOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [edit, setEdit] = useState<Edit | null>(null);
  const [pending, setPending] = useState(false);
  const busy = useRef(false);
  const filterInput = useRef<HTMLInputElement>(null);
  const filterButton = useRef<HTMLButtonElement>(null);
  const sortButton = useRef<HTMLButtonElement>(null);
  const query = search.trim().toLocaleLowerCase();
  const selected = lib.rootId === null ? null : { rootId: lib.rootId, folderPath: lib.folderRelPath };
  const { groups, matches } = useMemo(() => {
    const groups = new Map<string, FolderNode[]>();
    const matches = new Set<string>();
    for (const folder of lib.folders) {
      const nodes = groups.get(folder.root_id);
      if (nodes) nodes.push(folder);
      else groups.set(folder.root_id, [folder]);
      if (query && folder.name.toLocaleLowerCase().includes(query)) matches.add(folder.root_id);
    }
    return { groups, matches };
  }, [lib.folders, query]);

  useEffect(() => {
    if (!searchOpen) return;
    filterInput.current?.focus();
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || composingKey(event) || event.defaultPrevented || getDragOwner() || hasBlockingPanel()) return;
      if (isTypingTarget(event.target) && event.target !== filterInput.current) return;
      event.preventDefault();
      event.stopPropagation();
      setSearch("");
      setSearchOpen(false);
      if (event.target === filterInput.current) filterButton.current?.focus();
    }
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [searchOpen]);

  async function run(action: () => Promise<unknown>) {
    if (busy.current) throw new Error("正在处理另一项文件夹操作，请稍后再试");
    busy.current = true;
    setPending(true);
    try { await action(); }
    finally { busy.current = false; setPending(false); }
  }

  function perform(label: string, action: () => Promise<unknown>) {
    void run(action).catch((error: unknown) => notify(`${label}失败：${errorText(error)}`, "error"));
  }

  const drag = useFolderDrag({
    manual: sort === "manual" && !query,
    disabled: trashOpen || popup !== null || edit !== null || pending,
    commit: (source, drop) => {
      if (drop.edge === "inside") perform("移动文件夹", () => folderActions.move(source, drop.target));
      else {
        const edge = drop.edge;
        perform("调整文件夹顺序", () => folderActions.reorder(source, drop.target, edge));
      }
    },
  });

  function closeSearch() {
    setSearch("");
    setSearchOpen(false);
  }

  function choose(location: FolderLocation | null) {
    onLeaveTrash();
    lib.selectFolder(location?.rootId ?? null, location?.folderPath ?? undefined);
  }

  function startEdit(kind: Edit["kind"], location: FolderLocation, initial = "") {
    if (busy.current) return;
    closeSearch();
    onLeaveTrash();
    setCollapsedRoots((old) => {
      if (!old.has(location.rootId)) return old;
      const next = new Set(old);
      next.delete(location.rootId);
      return next;
    });
    setEdit({ kind, location, initial });
  }

  function context(event: MouseEvent<HTMLDivElement>, location: FolderLocation, name: string) {
    if (getDragOwner() || edit || hasBlockingPanel()) return;
    event.preventDefault();
    const row = event.currentTarget;
    row.querySelector<HTMLButtonElement>("[data-folder-select]")?.focus({ preventScroll: true });
    const rect = row.getBoundingClientRect();
    setPopup({ kind: "context", location, name, x: event.clientX || rect.left, y: event.clientY || rect.bottom });
  }

  const popupItems: FolderPopupItem[] = popup?.kind === "sort" ? SORTS.map(({ label, value }) => ({
    label, checked: value === sort, run: () => { setSort(value); sortButton.current?.focus(); },
  })) : popup?.kind === "context" ? [
    { label: "打开", icon: <FolderOpen size={14} />, run: () => choose(popup.location) },
    { label: "文件夹中打开", icon: <FolderSearch size={14} />, disabled: pending, run: () => perform("文件夹中打开", () => folderActions.reveal(popup.location)) },
    { label: "新建子文件夹", icon: <FolderPlus size={14} />, disabled: pending, run: () => startEdit("create", popup.location) },
    { label: "重命名", icon: <Pencil size={14} />, disabled: pending || popup.location.folderPath === null, run: () => startEdit("rename", popup.location, popup.name) },
    { label: "设为素材网默认入库目录", icon: <HardDriveDownload size={14} />, groupStart: true, disabled: pending, run: () => perform("设置默认入库目录", async () => {
      await portal.setDefaultDirectory(popup.location.rootId, popup.location.folderPath ?? "");
      notify("已设置素材网默认入库目录", "success");
    }) },
    { label: "移入回收站", icon: <Trash2 size={14} />, disabled: pending || popup.location.folderPath === null, danger: true, groupStart: true,
      run: () => perform("移入回收站", () => folderActions.trash(popup.location)) },
  ] : [];
  const events = { onSelect: choose, onContext: context, onDragStart: drag.start, inboxDrop };
  const cues = { external: dropTarget ?? (assetDrop !== null && lib.rootId ? { rootId: lib.rootId, folderPath: assetDrop || null } : null), source: drag.source, drop: drag.drop };
  const editView: FolderEditView | null = edit && {
    ...edit,
    content: <FolderNameEditor key={JSON.stringify(edit)} kind={edit.kind} initial={edit.initial}
      onSave={(name) => run(() => edit.kind === "create" ? folderActions.create(edit.location, name) : folderActions.rename(edit.location, name))}
      onDone={() => setEdit(null)} onCancel={() => setEdit(null)} />,
  };
  const visibleRoots = lib.roots.filter((root) => root.root_id === lib.rootId && (!query || matches.has(root.root_id)
    || baseName(root.display_path).toLocaleLowerCase().includes(query)));

  return (
    <aside className="folder-sidebar flex h-full w-48 shrink-0 flex-col border-r border-line bg-ink-1 text-[12px] min-[1100px]:w-56 min-[1400px]:w-60" aria-label="素材库">
      <nav className="flex min-h-[100px] flex-1 flex-col px-2 pb-1 pt-2" aria-label="素材与目录">
        <button type="button" data-testid="all-assets" aria-current={!trashOpen && !lib.crossSearch && (!selected || selected.folderPath === null) ? "true" : undefined}
          onClick={() => choose(null)} className="folder-sidebar-all">
          <LayoutGrid size={14} />全部素材
        </button>
        <div className="folder-sidebar-toolbar">
          <button ref={sortButton} type="button" data-testid="folder-sort" aria-haspopup="menu"
            aria-expanded={popup?.kind === "sort"} title={SORTS.find(({ value }) => value === sort)?.label}
            onClick={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              setPopup({ kind: "sort", x: rect.left, y: rect.bottom + 3 });
            }}>
            文件夹 <ChevronDown size={12} className={`transition-transform duration-200 ease-out-quint ${popup?.kind === "sort" ? "rotate-180" : ""}`} />
          </button>
          <button ref={filterButton} type="button" data-testid="folder-search-toggle" aria-label="搜索文件夹" title="搜索文件夹"
            aria-expanded={searchOpen} disabled={edit !== null} onClick={() => searchOpen ? closeSearch() : setSearchOpen(true)}><Search size={14} /></button>
          <button type="button" data-testid="folder-create" aria-label="新建文件夹" title={selected ? "在当前文件夹内新建" : "请先选择文件夹"}
            disabled={!selected || trashOpen || pending || edit !== null} onClick={() => selected && startEdit("create", selected)}><FolderPlus size={15} /></button>
          <button type="button" data-testid="folder-trash-toggle" aria-label="回收站" title="回收站"
            aria-pressed={trashOpen} disabled={pending} onClick={() => { setEdit(null); onToggleTrash(); }}><Trash2 size={14} /></button>
        </div>
        {searchOpen && <input ref={filterInput} data-testid="folder-search" type="search" aria-label="搜索文件夹"
          className="folder-sidebar-search" placeholder="搜索文件夹…" value={search} onChange={(e) => setSearch(e.target.value)} />}
        <div className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden pb-1">
          {visibleRoots.map((root) => {
            const location = { rootId: root.root_id, folderPath: null };
            const nodes = groups.get(root.root_id) ?? NO_FOLDERS;
            const create = editView?.kind === "create" && sameFolder(location, editView.location);
            const open = !!query || !collapsedRoots.has(root.root_id) || create;
            return (
              <div key={root.root_id}>
                <FolderRow {...events} location={location} name={baseName(root.display_path)} title={root.display_path} depth={0}
                  active={!trashOpen && sameFolder(selected, location)} cues={cues} open={open && (nodes.length > 0 || create)}
                  onToggle={nodes.length > 0 && !query ? () => setCollapsedRoots((old) => {
                    const next = new Set(old);
                    if (next.has(root.root_id)) next.delete(root.root_id);
                    else next.add(root.root_id);
                    return next;
                  }) : undefined} />
                {create && <div className="folder-inline-child pl-2.5">{editView.content}</div>}
                <div hidden={!open}>
                  <FolderTree {...events} rootId={root.root_id} nodes={nodes}
                    activePath={!trashOpen && lib.rootId === root.root_id ? lib.folderRelPath : null}
                    includeSubfolders={lib.includeSubfolders} cues={cues} query={query} sort={sort} edit={editView} />
                </div>
              </div>
            );
          })}
          {lib.rootsLoaded && !visibleRoots.length && <p className="px-2 py-1.5 text-[11px] text-fg-faint">{query ? "没有匹配的文件夹" : "暂无挂载目录"}</p>}
        </div>
      </nav>
      <TagSection lib={lib} onSelect={onLeaveTrash} />
      {popup && <FolderPopup key={popup.kind} x={popup.x} y={popup.y} label={popup.kind === "sort" ? "文件夹排序" : "文件夹操作"}
        items={popupItems} onClose={() => setPopup(null)} />}
    </aside>
  );
}
