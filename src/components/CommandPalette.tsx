// 职责：Ctrl+K 全局快速跳转与命令面板：直达素材库、文件夹、标签与常用操作。
// 输入：当前库状态、素材网状态、视图偏好与开关回调；仅打开时挂载，零常驻开销。
// 输出：键盘优先的命令浮层（↑/↓ 选择、Enter 执行、Esc 关闭），纯暗色高对比样式。
import {
  Folder, Globe, HardDrive, LayoutGrid, List, PanelRight, RefreshCw, Search, Settings, Tag, Trash2, Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Library } from "../hooks/useLibrary";
import type { BrowseLayout } from "../lib/browsePreferences";
import { baseName } from "../lib/media";
import type { SettingsTab } from "./SettingsModal";

interface CommandItem {
  id: string;
  group: string;
  label: string;
  hint?: string;
  keywords: string;
  icon: ReactNode;
  run: () => void;
}

export interface CommandPaletteProps {
  lib: Library;
  portalOpened: boolean;
  portalHasAwakeTabs: boolean;
  layout: BrowseLayout;
  inspectorOpen: boolean;
  onClose: () => void;
  onOpenPortal: () => void;
  onLeavePortal: () => void;
  onSuspendPortal: () => void;
  onToggleLayout: () => void;
  onToggleInspector: () => void;
  onToggleTrash: () => void;
  onOpenSettings: (tab: SettingsTab) => void;
}

export function CommandPalette(props: CommandPaletteProps) {
  const { lib, onClose } = props;
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const allItems = useMemo<CommandItem[]>(() => {
    const out: CommandItem[] = [
      props.portalOpened
        ? {
            id: "cmd-local", group: "操作", label: "返回本地素材库", hint: "素材库",
            keywords: "local library 本地 素材库 返回", icon: <HardDrive size={14} />,
            run: props.onLeavePortal,
          }
        : {
            id: "cmd-portal", group: "操作", label: "打开素材网浏览器", hint: "Portal",
            keywords: "portal browser web 素材网 浏览器 下载", icon: <Globe size={14} />,
            run: props.onOpenPortal,
          },
      {
        id: "cmd-layout", group: "操作",
        label: props.layout === "grid" ? "切换为列表视图" : "切换为图标网格视图",
        hint: props.layout === "grid" ? "Ctrl+PgUp" : "Ctrl+PgDn",
        keywords: "layout grid list 视图 列表 网格 图标",
        icon: props.layout === "grid" ? <List size={14} /> : <LayoutGrid size={14} />,
        run: props.onToggleLayout,
      },
      {
        id: "cmd-inspector", group: "操作",
        label: props.inspectorOpen ? "隐藏右侧检查器" : "显示右侧检查器",
        keywords: "inspector sidebar panel 检查器 侧栏 属性",
        icon: <PanelRight size={14} />,
        run: props.onToggleInspector,
      },
      {
        id: "cmd-rescan", group: "操作", label: "重新扫描当前素材库", hint: "F5",
        keywords: "scan refresh rescan 扫描 刷新 索引",
        icon: <RefreshCw size={14} />,
        run: () => { if (lib.rootId) void lib.scan(lib.rootId, false); },
      },
      {
        id: "cmd-trash", group: "操作", label: "打开 / 关闭回收站",
        keywords: "trash recycle bin 回收站 删除",
        icon: <Trash2 size={14} />,
        run: props.onToggleTrash,
      },
      ...(props.portalHasAwakeTabs ? [{
        id: "cmd-suspend", group: "操作", label: "立即挂起素材网后台网页（释放内存）",
        keywords: "suspend sleep memory portal 挂起 休眠 释放 内存 素材网",
        icon: <Zap size={14} />,
        run: props.onSuspendPortal,
      }] : []),
      {
        id: "cmd-set-perf", group: "设置", label: "打开设置 · 常规与性能",
        keywords: "settings performance 设置 性能 常规",
        icon: <Settings size={14} />,
        run: () => props.onOpenSettings("performance"),
      },
      {
        id: "cmd-set-ai", group: "设置", label: "打开设置 · AI 语义搜索",
        keywords: "settings ai search 设置 语义 搜索 模型",
        icon: <Settings size={14} />,
        run: () => props.onOpenSettings("ai"),
      },
      {
        id: "cmd-set-net", group: "设置", label: "打开设置 · 网络代理",
        keywords: "settings network proxy 设置 网络 代理",
        icon: <Settings size={14} />,
        run: () => props.onOpenSettings("network"),
      },
      {
        id: "cmd-set-sync", group: "设置", label: "打开设置 · 同步与备份",
        keywords: "settings sync backup 设置 同步 备份",
        icon: <Settings size={14} />,
        run: () => props.onOpenSettings("sync"),
      },
    ];

    for (const root of lib.roots) {
      const name = baseName(root.display_path);
      out.push({
        id: `root:${root.root_id}`,
        group: "素材库",
        label: name,
        hint: root.root_id === lib.rootId ? "当前" : root.display_path,
        keywords: `${name} ${root.display_path} 库 root`,
        icon: <HardDrive size={14} />,
        run: () => {
          props.onLeavePortal();
          lib.activateRoot(root.root_id);
        },
      });
    }

    if (lib.rootId) {
      for (const folder of lib.folders) {
        out.push({
          id: `folder:${folder.rel_dir}`,
          group: "文件夹",
          label: folder.rel_dir,
          hint: `${folder.total_count.toLocaleString()} 项`,
          keywords: `${folder.rel_dir} 文件夹 folder`,
          icon: <Folder size={14} />,
          run: () => {
            props.onLeavePortal();
            lib.selectFolder(lib.rootId, folder.rel_dir);
          },
        });
      }
    }

    for (const item of lib.tags) {
      out.push({
        id: `tag:${item.tag}`,
        group: "标签",
        label: `#${item.tag}`,
        hint: `${item.asset_count.toLocaleString()} 项`,
        keywords: `${item.tag} 标签 tag`,
        icon: <Tag size={14} />,
        run: () => {
          props.onLeavePortal();
          lib.setTagPrefix(lib.tagPrefix === item.tag ? null : item.tag);
        },
      });
    }

    return out;
  }, [lib, props]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return allItems.slice(0, 36);
    const terms = q.split(/\s+/).filter(Boolean);
    return allItems.filter((item) => {
      const hay = `${item.label} ${item.keywords} ${item.group}`.toLowerCase();
      return terms.every((t) => hay.includes(t));
    }).slice(0, 40);
  }, [allItems, query]);

  const safeIndex = Math.min(active, Math.max(0, filtered.length - 1));

  function execute(item: CommandItem | undefined) {
    if (!item) return;
    onClose();
    item.run();
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="快速跳转与命令面板"
      data-command-palette
      className="fixed inset-0 z-[92] flex items-start justify-center bg-black/60 px-4 pt-[12vh]"
      onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}
    >
      <div className="w-full max-w-[540px] animate-pop-in overflow-hidden rounded-dialog border border-line-strong bg-ink-2 shadow-dialog">
        <div className="flex items-center gap-2.5 border-b border-line px-3.5 py-2.5">
          <Search size={15} className="shrink-0 text-fg-faint" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => { setQuery(e.currentTarget.value); setActive(0); }}
            onKeyDown={(e) => {
              if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); }
              else if (e.key === "ArrowDown") { e.preventDefault(); setActive((i) => Math.min(filtered.length - 1, i + 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setActive((i) => Math.max(0, i - 1)); }
              else if (e.key === "Enter") { e.preventDefault(); execute(filtered[safeIndex]); }
            }}
            placeholder="跳转素材库、文件夹、标签，或输入命令…"
            className="min-w-0 flex-1 bg-transparent text-[13px] text-zinc-100 outline-none placeholder:text-fg-faint"
          />
          <kbd className="rounded-[4px] border border-line-strong bg-ink-3 px-1.5 py-0.5 text-[10px] text-fg-faint">Esc</kbd>
        </div>
        <div className="max-h-[52vh] overflow-y-auto p-1.5" role="listbox">
          {filtered.length === 0 ? (
            <p className="py-8 text-center text-[12px] text-fg-faint">没有匹配的文件夹、标签或命令</p>
          ) : (
            filtered.map((item, idx) => (
              <button
                key={item.id}
                type="button"
                role="option"
                aria-selected={idx === safeIndex}
                onMouseEnter={() => setActive(idx)}
                onClick={() => execute(item)}
                className={`flex w-full items-center gap-2.5 rounded-ctl px-2.5 py-2 text-left text-[12.5px] ${
                  idx === safeIndex ? "bg-accent-soft text-sky-100" : "text-zinc-200 hover:bg-white/[0.04]"
                }`}
              >
                <span className={idx === safeIndex ? "text-sky-300" : "text-fg-faint"}>{item.icon}</span>
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                <span className="max-w-[180px] shrink-0 truncate text-[11px] text-fg-faint">{item.hint ?? item.group}</span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
