// 职责：在波形或视频缩略图不可用的位置展示诊断与设置入口。
// 输入：失败卡片、缓存读取状态和共享媒体引擎健康快照。
// 输出：紧凑且可操作的本地错误提示，不单独轮询每张卡片。
import { useEngineHealth } from "../api/mediaEngine";
import { derivedFaultReason } from "../preview/mediaFaults";
import type { AssetCardView } from "../types/generated/AssetCardView";
import { MediaEngineLink } from "./MediaEngineLink";

export function DerivedMediaFault({ card, broken }: { card: AssetCardView; broken: boolean }) {
  const health = useEngineHealth();
  const reason = derivedFaultReason(card, broken, health);
  return <div data-derived-fault={card.media_type} className="relative z-[1] flex min-w-0 flex-col items-start rounded-[5px] bg-amber-400/10 px-1.5 py-0.5 text-[11px] leading-tight text-amber-200 ring-1 ring-amber-400/20">
    <span title={reason}>{reason}</span>
    <MediaEngineLink />
  </div>;
}
