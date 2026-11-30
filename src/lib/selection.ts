// 职责：定义 Win11 点击及框选的集合与锚点更新。
// 输入：拖动前选择、当前命中 ID 与修饰键。
// 输出：新的选择快照，不修改传入对象。
export type Modifiers = { ctrlKey: boolean; shiftKey: boolean };
export type Selection = { ids: ReadonlySet<string>; active: string | null; anchor: string | null };
export const EMPTY_SELECTION: Selection = { ids: new Set(), active: null, anchor: null };

export function singleSelection(id: string): Selection {
  return { ids: new Set([id]), active: id, anchor: id };
}

export function clickSelection(base: Selection, id: string, keys: Modifiers, range: Iterable<string> | null): Selection {
  if (keys.shiftKey && range !== null) {
    const ids = new Set(keys.ctrlKey ? base.ids : []);
    for (const hit of range) ids.add(hit);
    return { ids, active: id, anchor: base.anchor };
  }
  if (!keys.ctrlKey || keys.shiftKey) return keys.ctrlKey && keys.shiftKey
    ? { ids: new Set([...base.ids, id]), active: id, anchor: id }
    : singleSelection(id);
  const ids = new Set(base.ids);
  if (!ids.delete(id)) ids.add(id);
  return { ids, active: ids.has(id) ? id : base.active && ids.has(base.active) ? base.active : ids.values().next().value ?? null, anchor: id };
}

export function marqueeSelection(base: Selection, hits: ReadonlySet<string>, keys: Modifiers): Selection {
  const ids = new Set(keys.ctrlKey || keys.shiftKey ? base.ids : []);
  for (const id of hits) {
    if (!(keys.ctrlKey && !keys.shiftKey && ids.delete(id))) ids.add(id);
  }
  const active = base.active && ids.has(base.active) ? base.active : ids.values().next().value ?? null;
  return { ids, active, anchor: active };
}

export async function collectSelectionIds(
  load: (offset: number) => Promise<{ ids: readonly string[]; total: number }>, valid: () => boolean,
): Promise<Set<string> | null> {
  const ids = new Set<string>();
  const changed = () => new Error("查询结果在选择期间发生变化，请重试。");
  let total: number | undefined;
  let offset = 0;
  while (valid()) {
    const page = await load(offset);
    if (!valid()) return null;
    total ??= page.total;
    if (page.total !== total) throw changed();
    for (const id of page.ids) ids.add(id);
    offset += page.ids.length;
    if (ids.size !== offset || offset > total) throw changed();
    if (ids.size === total) return ids;
    if (!page.ids.length) throw changed();
  }
  return null;
}
