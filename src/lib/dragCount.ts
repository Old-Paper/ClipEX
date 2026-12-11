// 职责：显示跟随指针的多选拖拽数量角标。
// 输入：原始选择数量与指针视口坐标。
// 输出：不参与命中测试且可立即移除的装饰元素。
export function dragCount(count: number) {
  if (count < 2) return undefined;
  const element = document.createElement("span");
  element.dataset.assetDragCount = "";
  element.setAttribute("aria-hidden", "true");
  Object.assign(element.style, { position: "fixed", pointerEvents: "none", zIndex: "1000", padding: "1px 7px",
    borderRadius: "999px", background: "var(--color-sky-500)", color: "white", font: "600 11px/16px var(--font-sans)",
    fontVariantNumeric: "tabular-nums", boxShadow: "0 0 0 1px rgb(255 255 255 / 0.18), var(--shadow-float)" });
  element.textContent = String(count);
  document.body.append(element);
  return {
    move(x: number, y: number) { element.style.left = `${x + 13}px`; element.style.top = `${y + 13}px`; },
    remove() { element.remove(); },
  };
}
