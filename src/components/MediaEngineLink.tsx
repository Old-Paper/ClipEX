// 职责：把媒体故障提示定位到设置中的媒体引擎卡片。
// 输入：宿主提供的导航回调和用户的指针或键盘激活。
// 输出：不会触发卡片拖动、选择或双击预览的原生按钮。
import { createContext, useContext } from "react";

export const MediaEngineNavigation = createContext<() => void>(() => {});

export function MediaEngineLink() {
  const open = useContext(MediaEngineNavigation);
  return <button type="button" data-engine-link className="pointer-events-auto rounded text-left text-sky-300 underline underline-offset-2 hover:text-sky-100"
    onPointerDown={(event) => event.stopPropagation()} onDoubleClick={(event) => event.stopPropagation()}
    onClick={(event) => { event.stopPropagation(); open(); }}>前往媒体引擎设置</button>;
}
