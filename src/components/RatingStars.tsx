// 职责：共享单张和批量的 0–5 星交互。
// 输入：当前星级（批量不同值为 null）、禁用标记及点击回调。
// 输出：可聚焦、带可读名称的星级与清除按钮。
import { Star, X } from "lucide-react";

// Stars spring up on hover and dip on press; only scale/color animate.
const STAR = "grid size-6 place-items-center rounded-ctl transition-[scale,color] duration-200 ease-spring hover:scale-[1.18] active:scale-90";

export function RatingStars({ rating, onRate }: { rating: number | null; onRate: (rating: number) => void }) {
  return (
    <div role="group" aria-label="设置星级" className="flex items-center gap-px">
      {[1, 2, 3, 4, 5].map((value) => {
        const lit = (rating ?? 0) >= value;
        return (
          <button key={value} type="button" aria-label={`${value} 星`} aria-pressed={rating === value}
            title={rating === value ? "点击清除星级" : `${value} 星`} onClick={() => onRate(rating === value ? 0 : value)}
            className={`${STAR} ${lit ? "text-amber-300 drop-shadow-[0_0_5px_rgb(252_211_77/0.3)]" : "text-zinc-600 hover:text-amber-200/90"}`}>
            <Star size={14} strokeWidth={1.7} fill={lit ? "currentColor" : "none"} />
          </button>
        );
      })}
      <button type="button" aria-label="清除星级" title="清除星级" onClick={() => onRate(0)}
        className="ml-1 grid size-6 place-items-center rounded-ctl text-fg-faint hover:bg-white/[0.06] hover:text-zinc-200 active:scale-90">
        <X size={12} />
      </button>
    </div>
  );
}
