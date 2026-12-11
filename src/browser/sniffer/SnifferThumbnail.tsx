// 职责：按可见性读取主窗口使用的受限嗅探缩略图。
// 输入：标签身份、当前页面代数、行标识和展示图标。
// 输出：Rust 生成的数据图片；无预览或失败时显示类型图标。
import { useEffect, useRef, useState } from "react";
import { Film, Image, Music } from "lucide-react";
import type { SnifferItem } from "../../types/generated/SnifferItem";
import { thumbnailQueue } from "./downloadQueue";
import { sniffer } from "./ipc";

const ICONS = { image: Image, video: Film, audio: Music };
const DATA_IMAGE = /^data:image\/(?:png|jpeg|webp|gif|avif|bmp);base64,/i;

export function SnifferThumbnail({ tabId, epoch, item }: { tabId: string; epoch: string; item: SnifferItem }) {
  const node = useRef<HTMLDivElement>(null);
  const [image, setImage] = useState<{ tabId: string; epoch: string; key: string; src: string }>();
  const { key, preview, kind } = item;
  const Icon = ICONS[kind];
  const src = image?.tabId === tabId && image.epoch === epoch && image.key === key ? image.src : null;

  useEffect(() => {
    const element = node.current;
    if (!preview || !element) return;
    let live = true;
    let requested = false;
    const owner = {};
    const observer = new IntersectionObserver((entries) => {
      if (!live || requested || !entries.some(({ isIntersecting }) => isIntersecting)) return;
      requested = true;
      observer.disconnect();
      thumbnailQueue.add(owner, async () => {
        if (!live) return;
        try {
          const url = await sniffer.preview(tabId, epoch, key);
          if (live && DATA_IMAGE.test(url)) setImage({ tabId, epoch, key, src: url });
        } catch { /* A preview error does not affect downloading. */ }
      });
    });
    observer.observe(element);
    return () => {
      live = false;
      observer.disconnect();
      thumbnailQueue.discard(owner);
    };
  }, [tabId, epoch, key, preview]);

  return (
    <div ref={node} className="grid h-9 w-11 shrink-0 place-items-center overflow-hidden rounded-[5px] bg-ink-0 text-fg-faint ring-1 ring-white/[0.06]">
      {preview && src ? <img src={src} alt="" className="h-full w-full object-cover" onError={() => setImage((current) => current === image ? undefined : current)} />
        : <Icon size={16} aria-hidden="true" />}
    </div>
  );
}
