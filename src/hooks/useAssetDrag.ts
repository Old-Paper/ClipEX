// 职责：卡片左键按下并移动 ≥6px 才发起原生 OLE 拖出；拖拽前释放全部预览，拖拽期间全局互斥。
// 输入：卡片 pointerdown 事件与素材 UUID、preview engine 的 stopAllPreview、startAssetDrag IPC。
// 输出：pointerdown 处理器与 isAssetDragging() 查询；失败经 notice 通知条给出中文原因，不使用 HTML5 拖拽。
import { useCallback, type PointerEvent as ReactPointerEvent } from "react";
import { errorText, startAssetDrag, type IpcError } from "../api/ipc";
import { acquireDrag, getDragOwner } from "../lib/dragLock";
import { notify } from "../lib/notice";
import { stopAllPreview } from "../preview/engine";
import { endScrub } from "../preview/scrub";

export const DRAG_THRESHOLD_PX = 6;
/** Safety timeout for the post-drag click guard; a fresh pointerdown disarms it earlier. */
const CLICK_GUARD_MS = 1500;
export const INTERACTIVE = "button, a, input, textarea, select, [role='button'], [data-no-drag]";

const DRAG_ERRORS: Record<string, string> = {
  drag_busy: "已有一个拖拽正在进行",
  drag_empty: "没有可拖出的素材",
  drag_too_many: "一次最多拖出 200 个素材",
  invalid_id: "素材标识无效",
  asset_not_found: "素材未入库，或所在文件夹已离线",
  asset_unavailable: "原文件已被移动、删除，或所在磁盘已断开",
  root_changed: "挂载目录已变更，请重新扫描",
  reparse_point: "路径中包含符号链接或联接点，已拒绝",
  not_a_file: "原路径不是普通文件",
  private_root: "素材位于 ClipEX 私有目录内",
  path_mismatch: "路径复验不一致，已阻止拖出",
  unsupported_path: "该路径格式无法交给其他程序",
  invalid_path: "路径格式不受支持",
  ole_init_failed: "系统拖放组件初始化失败",
  drag_failed: "系统拖放失败",
};

const UIPI_HINT =
  "ClipEX 正以管理员身份运行。若 Premiere Pro / 资源管理器以普通权限运行，Windows 会拦截跨权限拖放，请以相同权限启动两端。";

const dragStartListeners = new Set<() => void>();
let uipiHinted = false;
let disarm: (() => void) | null = null;

/** True from the moment a drag is triggered until the native modal loop has returned. */
export function isAssetDragging(): boolean {
  return getDragOwner() === "asset";
}

export function onAssetDragStart(listener: () => void): () => void {
  dragStartListeners.add(listener);
  return () => { dragStartListeners.delete(listener); };
}

function dragErrorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "code" in error) {
    const reason = DRAG_ERRORS[(error as IpcError).code];
    if (reason) return `${reason}（${(error as IpcError).code}）`;
  }
  return errorText(error);
}

/** Armed when a drag triggers. Normally the WebView never sees the mouse-up (OLE captured it); if
 *  the button was released before the native loop started, the release still lands as a click on
 *  the card. Swallow exactly that click; any fresh pointerdown or the timeout disarms the guard. */
function armClickGuard(): () => void {
  let timer: number | undefined;
  const swallow = (event: MouseEvent) => {
    event.stopPropagation();
    event.preventDefault();
    disarmGuard();
  };
  function disarmGuard(): void {
    window.clearTimeout(timer);
    window.removeEventListener("click", swallow, true);
    window.removeEventListener("pointerdown", disarmGuard, true);
  }
  window.addEventListener("click", swallow, true);
  window.addEventListener("pointerdown", disarmGuard, true);
  return () => {
    timer = window.setTimeout(disarmGuard, CLICK_GUARD_MS);
  };
}

export async function beginDrag(assetIds: string[]): Promise<void> {
  const releaseDrag = acquireDrag("asset");
  if (!releaseDrag) return;
  const settleClickGuard = armClickGuard();
  try {
    if (assetIds.length > 200) {
      notify("一次最多拖出 200 个素材，请缩小选择。", "error");
      return;
    }
    for (const listener of dragStartListeners) listener();
    // Release all previews only after this gesture has claimed the native OLE drag slot.
    endScrub();
    stopAllPreview();
    const outcome = await startAssetDrag(assetIds);
    if (outcome.effect !== "copied" && outcome.elevated && !uipiHinted) {
      uipiHinted = true;
      notify(UIPI_HINT, "info");
    }
  } catch (error) {
    notify(`无法拖出素材：${dragErrorText(error)}`, "error");
  } finally {
    releaseDrag();
    settleClickGuard();
  }
}

function armDrag(event: ReactPointerEvent<HTMLElement>, assetIds: string[]): void {
  // Primary (left) mouse/pen button only; right-click menus, middle-click and touch are untouched.
  if (event.button !== 0 || !event.isPrimary || event.pointerType === "touch") return;
  if (getDragOwner() !== null || assetIds.length === 0) return;
  if (event.target instanceof Element && event.target.closest(INTERACTIVE)) return;
  disarm?.();
  const { pointerId, clientX: startX, clientY: startY } = event;

  const onMove = (move: PointerEvent) => {
    if (move.pointerId !== pointerId) return;
    // Button released outside the window without a pointerup reaching us.
    if ((move.buttons & 1) === 0) return disarm?.();
    if (Math.hypot(move.clientX - startX, move.clientY - startY) < DRAG_THRESHOLD_PX) return;
    disarm?.();
    void beginDrag(assetIds);
  };
  const onEnd = (end: PointerEvent) => {
    if (end.pointerId === pointerId) disarm?.();
  };
  const cleanup = () => {
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onEnd, true);
    window.removeEventListener("pointercancel", onEnd, true);
    window.removeEventListener("blur", cleanup);
    if (disarm === cleanup) disarm = null;
  };
  window.addEventListener("pointermove", onMove, true);
  window.addEventListener("pointerup", onEnd, true);
  window.addEventListener("pointercancel", onEnd, true);
  window.addEventListener("blur", cleanup);
  disarm = cleanup;
}

/** Arm one card's drag without interrupting hover seek or ordinary clicks. */
export function useAssetDrag(assetId: string, selectedIds: ReadonlySet<string>): (event: ReactPointerEvent<HTMLElement>) => void {
  return useCallback((event: ReactPointerEvent<HTMLElement>) => {
    const ids = [assetId];
    if (selectedIds.has(assetId)) {
      for (const id of selectedIds) {
        if (id !== assetId) ids.push(id);
        if (ids.length === 201) break; // Preserve an overflow sentinel, not a partial selection.
      }
    }
    armDrag(event, ids);
  }, [assetId, selectedIds]);
}
