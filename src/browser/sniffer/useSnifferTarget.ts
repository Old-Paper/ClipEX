// 职责：把活动库目录同步给原生网页的一键保存和批量归档。
// 输入：主窗口当前目标和按顺序执行的素材网命令队列。
// 输出：只有 Rust 已确认当前目录时才可用的下载目标及错误。
import { useLayoutEffect, useState } from "react";
import { errorText } from "../../api/ipc";
import type { PortalDestination } from "../../types/generated/PortalDestination";
import type { PortalWorkspace } from "../../portal/usePortalWorkspace";
import { sniffer } from "./ipc";

export function useSnifferTarget(target: PortalDestination | null, ready: boolean, sequence: PortalWorkspace["sequence"]) {
  const [result, setResult] = useState<{ target: PortalDestination | null; error: string | null }>();

  useLayoutEffect(() => {
    let live = true;
    setResult(undefined);
    // 先于本次原生启动排队，再在就绪时确认当前目录。
    void sequence(async () => {
      if (!live) return;
      await sniffer.quickTarget(target);
      if (live) setResult({ target, error: null });
    }).catch((reason: unknown) => { if (live) setResult({ target, error: errorText(reason) }); });
    // 不发送异步清理；切出后由原生视口隐藏流程撤销页面来源。
    return () => { live = false; };
  }, [target, ready, sequence]);

  const current = ready && result?.target === target ? result : undefined;
  return { confirmedTarget: current && !current.error ? current.target : null, targetError: current?.error ?? null };
}
