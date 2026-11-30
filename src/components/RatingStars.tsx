// 职责：共享单张和批量的 0–5 星交互。
// 输入：当前星级（批量不同值为 null）、禁用标记及点击回调。
// 输出：可聚焦、带可读名称的星级与清除按钮。
import { Star, X } from "lucide-react";

export function RatingStars({ rating, onRate }: { rating: number | null; onRate: (rating: number) => void }) {
  return (
    <div role="group" aria-label="设置星级" className="flex items-center gap-0.5">
      {[1, 2, 3, 4, 5].map((value) => (
        <button key={value} type="button" aria-label={`${value} 星`} aria-pressed={rating === value}
          title={rating === value ? "点击清除星级" : `${value} 星`} onClick={() => onRate(rating === value ? 0 : value)}
          className={`grid size-6 place-items-center rounded hover:bg-white/[0.07] ${(rating ?? 0) >= value ? "text-amber-300" : "text-zinc-500 hover:text-amber-200"}`}>
          <Star size={14} fill={(rating ?? 0) >= value ? "currentColor" : "none"} />
        </button>
      ))}
      <button type="button" aria-label="清除星级" title="清除星级" onClick={() => onRate(0)} className="ml-1 grid size-6 place-items-center rounded text-zinc-500 hover:bg-white/[0.07] hover:text-zinc-200">
        <X size={13} />
      </button>
    </div>
  );
}
