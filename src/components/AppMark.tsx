// 职责：标签栏使用的 ClipEX 标志，与 src-tauri/icons 的应用图标同一图形（叠放素材卡 + 播放键）。
// 输入：可选尺寸（像素）。
// 输出：纯装饰的内联 SVG，aria-hidden；渐变 id 用 useId 防止重复。
import { useId } from "react";

export function AppMark({ size = 20 }: { size?: number }) {
  const id = useId();
  const card = `${id}-card`;
  return (
    <svg width={size} height={size} viewBox="230 200 600 560" aria-hidden="true" className="shrink-0 drop-shadow-[0_2px_6px_oklch(0.6_0.17_254/.45)]">
      <defs>
        <linearGradient id={card} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#7cc0ff" />
          <stop offset="0.55" stopColor="#4a8df5" />
          <stop offset="1" stopColor="#2a63d8" />
        </linearGradient>
      </defs>
      <rect x="426" y="246" width="380" height="252" rx="44" transform="rotate(-16 616 372)"
        fill="#4a8df5" fillOpacity="0.2" stroke="#7cc0ff" strokeOpacity="0.45" strokeWidth="18" />
      <rect x="352" y="306" width="432" height="292" rx="50" transform="rotate(-8 568 452)"
        fill="#4a8df5" fillOpacity="0.38" stroke="#7cc0ff" strokeOpacity="0.65" strokeWidth="18" />
      <rect x="254" y="378" width="516" height="364" rx="64" fill={`url(#${card})`} />
      <path d="M470 490 L470 630 L590 560 Z" fill="#fff" stroke="#fff" strokeWidth="44" strokeLinejoin="round" />
    </svg>
  );
}
