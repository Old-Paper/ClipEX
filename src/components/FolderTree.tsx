// 职责：渲染可排序、搜索和展开的实体目录；保留目录行命中契约。
// 输入：单根目录节点、当前选中范围、编辑目标、搜索和拖放提示。
// 输出：选择、上下文菜单、指针拖拽、就地编辑及可见目录计数。
import { ChevronRight, Folder, FolderOpen } from "lucide-react";
import { useEffect, useMemo, useState, type CSSProperties, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import { parentPath, sameFolder, type FolderLocation, type FolderSort } from "../lib/folderSidebar";
import type { FolderDrop } from "../hooks/useFolderDrag";
import type { InboxDrop } from "../hooks/useInboxOrganizer";
import type { FolderNode } from "../types/generated/FolderNode";

interface RowEvents {
  inboxDrop?: InboxDrop;
  onSelect: (location: FolderLocation) => void;
  onContext: (event: MouseEvent<HTMLDivElement>, location: FolderLocation, name: string) => void;
  onDragStart: (event: PointerEvent<HTMLButtonElement>, location: FolderLocation) => void;
}

interface DragCues {
  external: FolderLocation | null;
  source: FolderLocation | null;
  drop: FolderDrop | null;
}

export interface FolderEditView {
  location: FolderLocation;
  kind: "create" | "rename";
  content: ReactNode;
}

interface TreeProps extends RowEvents {
  rootId: string;
  nodes: FolderNode[];
  activePath: string | null;
  includeSubfolders: boolean;
  query: string;
  sort: FolderSort;
  cues: DragCues;
  edit: FolderEditView | null;
}

const byName = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

function addAncestors(paths: Set<string>, path: string | null) {
  for (let next = path; next !== null; next = parentPath(next)) paths.add(next);
}

export function FolderTree({ rootId, nodes, activePath, includeSubfolders, query, sort, cues, edit, ...events }: TreeProps) {
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const editPath = edit?.location.rootId === rootId ? edit.location.folderPath : null;
  const children = useMemo(() => {
    const visible = new Set<string>();
    for (const node of nodes) {
      if (query && node.name.toLocaleLowerCase().includes(query)) addAncestors(visible, node.rel_dir);
    }
    const groups = new Map<string | null, FolderNode[]>();
    for (const node of nodes) {
      if (query && !visible.has(node.rel_dir)) continue;
      const siblings = groups.get(node.parent_rel_dir);
      if (siblings) siblings.push(node);
      else groups.set(node.parent_rel_dir, [node]);
    }
    if (sort !== "manual") {
      for (const siblings of groups.values()) {
        siblings.sort((a, b) => (sort === "count" ? b.total_count - a.total_count : 0)
          || byName.compare(a.name, b.name) || (a.rel_dir < b.rel_dir ? -1 : 1));
      }
    }
    return groups;
  }, [nodes, query, sort]);

  useEffect(() => {
    const activeParent = activePath === null ? null : parentPath(activePath);
    const editParent = editPath === null ? null : edit?.kind === "create" ? editPath : parentPath(editPath);
    if (activeParent === null && editParent === null) return;
    setExpanded((old) => {
      const next = new Set(old);
      addAncestors(next, activeParent);
      addAncestors(next, editParent);
      return next.size === old.size ? old : next;
    });
  }, [activePath, editPath, edit?.kind]);

  function toggle(path: string) {
    setExpanded((old) => {
      const next = new Set(old);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }

  function renderChildren(parent: string | null, depth: number): ReactNode {
    return children.get(parent)?.map((node) => {
      const path = node.rel_dir;
      const location = { rootId, folderPath: path };
      const create = edit?.kind === "create" && sameFolder(location, edit.location);
      const rename = edit?.kind === "rename" && sameFolder(location, edit.location);
      const hasChildren = children.has(path);
      const open = !!query || expanded.has(path) || create;
      return (
        <li key={path}>
          <FolderRow
            {...events}
            location={location}
            name={node.name}
            title={path}
            depth={depth}
            active={activePath === path}
            count={includeSubfolders ? node.total_count : node.direct_count}
            open={open && (hasChildren || create)}
            onToggle={hasChildren && !query ? () => toggle(path) : undefined}
            editor={rename ? edit.content : undefined}
            cues={cues}
          />
          {create && <div className="folder-inline-child" style={indent(depth + 1)}>{edit.content}</div>}
          {hasChildren && open && <ul>{renderChildren(path, depth + 1)}</ul>}
        </li>
      );
    });
  }

  return <ul>{renderChildren(null, 1)}</ul>;
}

function indent(depth: number): CSSProperties {
  return { paddingInlineStart: Math.min(depth, 8) * 12 };
}

interface RowProps extends RowEvents {
  location: FolderLocation;
  name: string;
  title: string;
  depth: number;
  active: boolean;
  count?: number;
  open: boolean;
  onToggle?: () => void;
  editor?: ReactNode;
  cues: DragCues;
}

export function FolderRow({ location, name, title, depth, active, count, open, onToggle, cues, editor, onSelect, onContext, onDragStart, inboxDrop }: RowProps) {
  const Icon = open ? FolderOpen : Folder;
  return (
    <div
      {...inboxDrop?.(location, "tree")}
      data-drop-root-id={location.rootId}
      data-folder-path={location.folderPath ?? ""}
      data-drop-row
      data-drop-target={sameFolder(location, cues.external) || undefined}
      data-folder-dragging={sameFolder(location, cues.source) || undefined}
      data-folder-drop={sameFolder(location, cues.drop?.target ?? null) ? cues.drop?.edge : undefined}
      data-folder-current={active || undefined}
      className="folder-sidebar-row group"
      style={indent(depth)}
      onContextMenu={(e) => { if (!editor) onContext(e, location, name); }}
    >
      {onToggle ? <FolderDisclosure name={name} open={open} onToggle={onToggle} /> : <span className="w-5 shrink-0" />}
      {editor ?? (
        <button
          type="button"
          title={title}
          data-folder-select
          data-root-id={location.folderPath === null ? location.rootId : undefined}
          aria-current={active ? "true" : undefined}
          onPointerDown={(e) => onDragStart(e, location)}
          onClick={() => onSelect(location)}
          className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-ctl pr-2 text-left"
        >
          <Icon size={14} className={`shrink-0 transition-colors duration-150 ${active ? "text-sky-300" : "text-fg-faint group-hover:text-fg-muted"}`} />
          <span className="min-w-0 flex-1 truncate">{name}</span>
          {count !== undefined && <span className={`text-[11px] tabular-nums ${active ? "text-sky-200/70" : "text-fg-faint"}`}>{count}</span>}
        </button>
      )}
    </div>
  );
}

function FolderDisclosure({ name, open, onToggle }: { name: string; open: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      aria-label={`${open ? "收起" : "展开"} ${name}`}
      aria-expanded={open}
      onClick={onToggle}
      className="grid h-5 w-5 shrink-0 place-items-center rounded-[4px] text-fg-faint hover:bg-white/[0.08] hover:text-zinc-200"
    >
      <ChevronRight size={12} className={`transition-transform duration-200 ease-out-quint ${open ? "rotate-90" : ""}`} />
    </button>
  );
}
