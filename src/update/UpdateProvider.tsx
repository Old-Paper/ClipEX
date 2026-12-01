// 职责：把主窗口更新控制器共享给设置和工具栏。
// 输入：更新检查 Hook 与主窗口子组件。
// 输出：更新状态与操作的 React 上下文。
import { createContext, useContext, type ReactNode } from "react";
import { useUpdateCheck } from "./useUpdateCheck";

const UpdateContext = createContext<ReturnType<typeof useUpdateCheck> | null>(null);

export function UpdateProvider({ children }: { children: ReactNode }) {
  const controller = useUpdateCheck();
  return <UpdateContext.Provider value={controller}>{children}</UpdateContext.Provider>;
}

export function useUpdate() {
  const value = useContext(UpdateContext);
  if (!value) throw new Error("UpdateProvider is required");
  return value;
}
