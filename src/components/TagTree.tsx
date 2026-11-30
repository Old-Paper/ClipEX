// 职责：由平铺标签派生可展开的斜杠层级，仅展示真实节点精确计数。
// 输入：生成的 TagSummary、当前前缀和选择回调。
// 输出：独立的折叠控件与可选节点，虚拟父节点没有计数。
import { ChevronDown, ChevronRight } from "lucide-react";
import { useMemo, useState } from "react";
import type { TagSummary } from "../types/generated/TagSummary";

interface Node {
  label: string;
  path: string;
  count?: number;
  children: Map<string, Node>;
}

function buildTree(tags: TagSummary[]) {
  const roots = new Map<string, Node>();
  for (const { tag, asset_count } of tags) {
    let children = roots;
    let path = "";
    for (const label of tag.split("/")) {
      path = path ? `${path}/${label}` : label;
      let node = children.get(label);
      if (!node) {
        node = { label, path, children: new Map() };
        children.set(label, node);
      }
      if (path === tag) node.count = asset_count;
      children = node.children;
    }
  }
  return roots;
}

export function TagTree({ tags, active, onSelect }: {
  tags: TagSummary[];
  active: string | null;
  onSelect: (prefix: string | null) => void;
}) {
  const tree = useMemo(() => buildTree(tags), [tags]);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  function render(nodes: Map<string, Node>, depth: number) {
    return [...nodes.values()].map((node) => {
      const open = expanded.has(node.path);
      const selected = active === node.path;
      const Icon = open ? ChevronDown : ChevronRight;
      return (
        <div key={node.path}>
          <div style={{ paddingLeft: Math.min(depth, 8) * 11 }}
            className={`flex h-7 items-center rounded pr-1 ${selected ? "bg-sky-500/15 text-sky-100" : "text-zinc-300 hover:bg-white/[0.04]"}`}>
            {node.children.size ? (
              <button type="button" aria-expanded={open} aria-label={`${open ? "折叠" : "展开"}标签 ${node.path}`}
                className="grid h-full w-5 shrink-0 place-items-center text-zinc-500 hover:text-zinc-200"
                onClick={() => setExpanded((old) => {
                  const next = new Set(old);
                  if (next.has(node.path)) next.delete(node.path);
                  else next.add(node.path);
                  return next;
                })}><Icon size={12} /></button>
            ) : <span className="w-5 shrink-0" />}
            <button type="button" data-tag-prefix={node.path} aria-pressed={selected} title={node.path}
              onClick={() => onSelect(selected ? null : node.path)} className="flex h-full min-w-0 flex-1 items-center justify-between gap-1 text-left">
              <span className="truncate">{node.label}</span>
              {node.count !== undefined && <span className="text-[10px] tabular-nums opacity-60">{node.count}</span>}
            </button>
          </div>
          {open && render(node.children, depth + 1)}
        </div>
      );
    });
  }
  return tree.size ? <div>{render(tree, 0)}</div> : <p className="px-2 py-1 text-[11px] text-zinc-500">暂无标签</p>;
}
