// 职责：测量 Windows CDP 悬停进入到单例视频地址生效的浏览器时间。
// 输入：目标素材名、实际可信 pointerover 与 video[src] 属性变化。
// 输出：浏览器单调时钟的毫秒差，不读取或记录媒体地址及访问令牌。
export function armHoverTimer(filename) {
  const video = document.querySelector('video[data-singleton]');
  const card = [...document.querySelectorAll('[data-asset-id]')].find((el) =>
    [...el.querySelectorAll('[title]')].some((label) => label.title === filename));
  if (!video || !card || video.hasAttribute('src')) return false;
  window.__step11aHoverTimer?.dispose();
  let start = null;
  const timing = { elapsed: null, dispose };
  const observer = new MutationObserver(() => {
    if (start !== null && video.hasAttribute('src')) {
      timing.elapsed = performance.now() - start;
      dispose();
    }
  });
  function enter(event) {
    if (event.isTrusted && card.contains(event.target) && !card.contains(event.relatedTarget)) {
      start = performance.now();
    }
  }
  function dispose() {
    document.removeEventListener('pointerover', enter, true);
    observer.disconnect();
  }
  document.addEventListener('pointerover', enter, true);
  observer.observe(video, { attributes: true, attributeFilter: ['src'] });
  window.__step11aHoverTimer = timing;
  return true;
}
