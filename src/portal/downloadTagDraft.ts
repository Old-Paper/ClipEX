// 职责：把归档卡的手动标签草稿覆盖到最新网页标签快照。
// 输入：Rust 快照、用户添加和删除的标签。
// 输出：去重后的显示与归档标签，不复活手动删除或挤掉手动添加。
export const tagKey = (tag: string) => tag.normalize("NFC").trim().toLowerCase();

export function downloadTags(web: string[], added: string[], removed: string[]) {
  const seen = new Set([...removed, ...added].map(tagKey));
  const inherited = web.filter((tag) => {
    const key = tagKey(tag);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  return [...inherited.slice(0, Math.max(0, 30 - added.length)), ...added].slice(0, 30);
}
