// 职责：按素材 UUID 对已校验的本地预览路径做短 TTL 的字符串 LRU 与请求单飞。
// 输入：素材 UUID、getPreviewPath 返回的已校验路径。
// 输出：可复用的路径字符串；不保存卡片、媒体数据或解码资源。
import { getPreviewPath } from "../api/ipc";

export const PREFETCH_DELAY_MS = 150;
const MAX_ENTRIES = 64;
const TTL_MS = 30_000;
// Budget UTF-16 at two bytes per code unit, plus per-entry bookkeeping and map headroom.
const MAX_CACHE_BYTES = 12 * 1024;
const ENTRY_ALLOWANCE_BYTES = 128;
const entries = new Map<string, { path: string; expires: number; bytes: number }>();
const pending = new Map<string, Promise<string | null>>();
let cacheBytes = 0;

function remove(assetId: string): void {
  const entry = entries.get(assetId);
  if (!entry) return;
  cacheBytes -= entry.bytes;
  entries.delete(assetId);
}

export function getCachedPath(assetId: string): string | undefined {
  const entry = entries.get(assetId);
  if (!entry) return;
  if (entry.expires <= performance.now()) {
    remove(assetId);
    return;
  }
  entries.delete(assetId);
  entries.set(assetId, entry);
  return entry.path;
}

function remember(assetId: string, path: string): void {
  const bytes = 2 * (assetId.length + path.length) + ENTRY_ALLOWANCE_BYTES;
  if (bytes > MAX_CACHE_BYTES) return;
  remove(assetId);
  while (entries.size >= MAX_ENTRIES || cacheBytes + bytes > MAX_CACHE_BYTES) {
    const oldest = entries.keys().next().value;
    if (oldest === undefined) break;
    remove(oldest);
  }
  entries.set(assetId, { path, expires: performance.now() + TTL_MS, bytes });
  cacheBytes += bytes;
}

export function prefetchPath(assetId: string): Promise<string | null> {
  const cached = getCachedPath(assetId);
  if (cached !== undefined) return Promise.resolve(cached);
  const active = pending.get(assetId);
  if (active) return active;
  const request = getPreviewPath(assetId).then((path) => {
    // A scan or player error can invalidate an in-flight result before it arrives.
    if (pending.get(assetId) !== request) return null;
    if (path !== null) remember(assetId, path);
    return path;
  }).finally(() => {
    if (pending.get(assetId) === request) pending.delete(assetId);
  });
  pending.set(assetId, request);
  return request;
}

export function invalidatePath(assetId: string): void {
  remove(assetId);
  pending.delete(assetId);
}

export function clearPathCache(): void {
  entries.clear();
  pending.clear();
  cacheBytes = 0;
}
