// 职责：素材展示的纯函数：asset URL 拼接、时长/尺寸格式化、卡片高度与降级判定。
// 输入：ts-rs 生成的 AssetCardView、缩略图缓存根与 Rust 返回的绝对路径/编码名。
// 输出：convertFileSrc URL、显示文本与布局数值；无副作用、无 IPC。
import { convertFileSrc } from "@tauri-apps/api/core";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { MediaType } from "../types/generated/MediaType";

/** Caption strip under every thumbnail (file name + meta line). */
export const CARD_CAPTION_PX = 40;
export const GRID_GAP_PX = 10;
export const PAGE_SIZE = 200;

export function isProfessionalStill(ext: string | null): boolean {
  const value = ext?.toLowerCase();
  return value === "psd" || value === "exr";
}

const STILL_THUMB_URL = /^http:\/\/127\.0\.0\.1:([1-9][0-9]{0,4})\/still-thumb\?asset_id=([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})&token=[A-Za-z0-9_-]+$/;

/** Normal covers are cache-relative; PSD/EXR covers are authenticated loopback URLs. */
export function thumbUrl(thumbsRoot: string | null, card: AssetCardView): string | null {
  const url = card.thumb_rel_path;
  if (card.thumb_status !== "ready" || !url) return null;
  if (isProfessionalStill(card.ext)) {
    const match = STILL_THUMB_URL.exec(url);
    return match?.[0] === url && Number(match[1]) <= 65535 && match[2] === card.asset_id ? url : null;
  }
  return cachedThumbUrl(thumbsRoot, url);
}

export function cachedThumbUrl(thumbsRoot: string | null, url: string | null): string | null {
  if (!thumbsRoot || !url) return null;
  const sep = thumbsRoot.includes("\\") ? "\\" : "/";
  const rel = url.split("/").join(sep);
  return convertFileSrc(`${thumbsRoot.replace(/[\\/]+$/, "")}${sep}${rel}`);
}

export function fileUrl(absPath: string): string {
  return convertFileSrc(absPath);
}

const DEFAULT_RATIO: Record<MediaType, number> = {
  image: 3 / 4,
  video: 9 / 16,
  audio: 9 / 16,
  other: 3 / 4,
};

/** Height/width of the thumbnail box, clamped so extreme panoramas or strips stay usable. */
export function thumbRatio(card: AssetCardView): number {
  if (card.width && card.height && card.width > 0 && card.height > 0) {
    return Math.min(1.6, Math.max(0.4, card.height / card.width));
  }
  return DEFAULT_RATIO[card.media_type ?? "other"];
}

export function formatDuration(ms: number | null | undefined): string {
  if (ms == null || ms < 0) return "";
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const mm = h > 0 ? String(m).padStart(2, "0") : String(m);
  return `${h > 0 ? `${h}:` : ""}${mm}:${String(s).padStart(2, "0")}`;
}

export function formatResolution(card: AssetCardView): string {
  return card.width && card.height ? `${card.width} × ${card.height}` : "—";
}

export function formatResolutionTier(card: AssetCardView): string {
  if (card.media_type !== "video" || !card.width || !card.height) return "";
  const longest = Math.max(card.width, card.height);
  if (longest >= 3840) return "4K";
  if (longest >= 2560) return "2K";
  if (longest >= 1920) return "1080p";
  if (longest >= 1280) return "720p";
  return "";
}

export const MEDIA_LABEL: Record<MediaType, string> = {
  image: "图片",
  video: "视频",
  audio: "音频",
  other: "其他",
};

/** Browser-decodable still formats; others keep the 320px cover in zoom/Quick Look. */
const WEB_IMAGE = new Set(["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "svg", "ico"]);
export function canShowOriginalImage(ext: string | null): boolean {
  return WEB_IMAGE.has((ext ?? "").toLowerCase());
}

export function baseName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const idx = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  return idx >= 0 ? trimmed.slice(idx + 1) || trimmed : trimmed;
}

/** Display-only: drop the Windows verbatim prefix (`\\?\C:\…`, `\\?\UNC\host\…`). */
export function displayPath(path: string): string {
  if (path.startsWith("\\\\?\\UNC\\")) return `\\\\${path.slice(8)}`;
  if (/^\\\\\?\\[A-Za-z]:\\/.test(path)) return path.slice(4);
  return path;
}

export { isTypingTarget } from "./hotkeyProtection";
