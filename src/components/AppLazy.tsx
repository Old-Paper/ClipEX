// 职责：为低频重型面板提供 React.lazy 按需分包包装，压低首屏主包体积。
// 输入：原组件的完整属性；在触发显示后异步加载对应 chunk。
// 输出：带 Suspense 兜底的延迟渲染组件，不改变原有 DOM 结构与交互契约。
import { lazy, Suspense, type ComponentProps } from "react";
import type { PortalWorkspacePane as PortalWorkspacePaneType } from "../portal/PortalWorkspacePane";
import type { TrashView as TrashViewType } from "./TrashView";
import type { QuickLook as QuickLookType } from "../preview/QuickLook";
import type { OnboardingDialog as OnboardingDialogType } from "../onboarding/OnboardingDialog";
import type { CommandPaletteProps } from "./CommandPalette";

const PortalWorkspacePane = lazy(() =>
  import("../portal/PortalWorkspacePane").then((m) => ({ default: m.PortalWorkspacePane })),
);
const TrashView = lazy(() =>
  import("./TrashView").then((m) => ({ default: m.TrashView })),
);
const QuickLook = lazy(() =>
  import("../preview/QuickLook").then((m) => ({ default: m.QuickLook })),
);
const OnboardingDialog = lazy(() =>
  import("../onboarding/OnboardingDialog").then((m) => ({ default: m.OnboardingDialog })),
);
const CommandPalette = lazy(() =>
  import("./CommandPalette").then((m) => ({ default: m.CommandPalette })),
);

const paneFallback = (
  <div role="status" className="flex min-h-0 flex-1 items-center justify-center bg-ink-0 text-[12px] text-fg-faint">
    正在加载…
  </div>
);

export function LazyPortalWorkspacePane(props: ComponentProps<typeof PortalWorkspacePaneType>) {
  return <Suspense fallback={paneFallback}><PortalWorkspacePane {...props} /></Suspense>;
}

export function LazyTrashView(props: ComponentProps<typeof TrashViewType>) {
  return <Suspense fallback={paneFallback}><TrashView {...props} /></Suspense>;
}

export function LazyQuickLook(props: ComponentProps<typeof QuickLookType>) {
  return <Suspense fallback={null}><QuickLook {...props} /></Suspense>;
}

export function LazyOnboardingDialog(props: ComponentProps<typeof OnboardingDialogType>) {
  return <Suspense fallback={null}><OnboardingDialog {...props} /></Suspense>;
}

export function LazyCommandPalette(props: CommandPaletteProps) {
  return <Suspense fallback={null}><CommandPalette {...props} /></Suspense>;
}
