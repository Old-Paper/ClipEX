// 职责：显示纯音轨容器的静态封面，缺少可解码封面时显示音乐占位图标。
// 输入：Rust 已验签、前端已收窄为静态图像类型的封面 data URL。
// 输出：快速预览和悬停可共用的封面；不访问网络，也不显示卡片的原视频缩略图。
import { Music2 } from "lucide-react";
import { useDecodedImage } from "./helpers";

export function AudioContainerCover({ cover, hover = false }: { cover: string | null; hover?: boolean }) {
  const decoded = useDecodedImage(cover);
  return (
    <div
      data-quicklook-content={hover ? undefined : "audio"}
      data-audio-container-cover={decoded ? "attached" : "placeholder"}
      className={hover
        ? "pointer-events-none absolute inset-0 grid place-items-center overflow-hidden bg-ink-1"
        : "pointer-events-auto grid aspect-square max-h-full max-w-full animate-stage-in place-items-center overflow-hidden rounded-card bg-ink-1 shadow-dialog"}
      style={hover ? undefined : { width: "min(52vh, calc(100vw - 144px))" }}
    >
      {decoded ? (
        <img src={decoded} alt="音频封面" draggable={false} className="size-full min-h-0 object-contain" />
      ) : (
        <Music2 aria-label="无音频封面" className={hover ? "size-7 text-fg-faint" : "size-12 text-fg-faint"} strokeWidth={1.4} />
      )}
    </div>
  );
}
