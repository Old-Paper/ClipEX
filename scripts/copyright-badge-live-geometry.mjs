// 职责：量测版权图标、现有角标与悬停条的真实桌面布局。
// 输入：网格或列表中的有标注音频及视频卡片，以及 CDP 输入。
// 输出：可复核的 CSS 像素边界、格式文字是否完整、悬停充能和播放进度条证据。
import assert from 'node:assert/strict';

export async function observeGeometry(page, selectors) {
  const geometry = [];
  for (const selector of selectors) {
    const audio = selector.endsWith('.wav"]');
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 20, y: 20 });
    const target = await page.eval((css, format) => {
      const card = document.querySelector(css);
      const thumb = card.querySelector('[data-thumb]');
      const toRect = node => {
        const { left, top, right, bottom, width, height } = node.getBoundingClientRect();
        return { left, top, right, bottom, width, height };
      };
      const stable = () => {
        const label = [...thumb.querySelectorAll('span')].find(node => node.textContent === format && node.children.length === 0);
        return {
          thumb: toRect(thumb), badge: toRect(thumb.querySelector('[data-testid="asset-copyright-badge"]')),
          rating: toRect(thumb.querySelector('[data-rating="4"]')), note: toRect(thumb.querySelector('[title="有备注"]')),
          format: { ...toRect(label), visibleWidth: label.clientWidth, contentWidth: label.scrollWidth },
        };
      };
      window.__copyrightChargeProbe?.disconnect();
      window.__copyrightChargeRects = null;
      window.__copyrightChargeProbe = new MutationObserver(() => {
        const bar = thumb.querySelector('.charge-bar');
        if (!bar) return;
        window.__copyrightChargeRects = { ...stable(), charge: toRect(bar.parentElement) };
        window.__copyrightChargeProbe.disconnect();
      });
      window.__copyrightChargeProbe.observe(thumb, { childList: true, subtree: true });
      const bounds = stable();
      return { x: Math.round(bounds.thumb.left + bounds.thumb.width / 2), y: Math.round(bounds.thumb.top + bounds.thumb.height / 2) };
    }, selector, audio ? 'WAV' : 'MP4');
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...target });
    const rects = await page.wait(`hover charging geometry ${selector}`, () => window.__copyrightChargeRects);
    const active = audio ? await page.wait(`live WAV hover progress ${selector}`, () => {
      const progress = document.querySelector('[data-hover-progress="audio"]');
      const player = document.querySelector('audio[data-singleton="audio"]');
      if (!progress || !player || player.paused || player.currentTime <= 0 || !player.currentSrc) return false;
      const box = node => {
        const { left, top, right, bottom, width, height } = node.getBoundingClientRect();
        return { left, top, right, bottom, width, height };
      };
      return { duration: player.duration, time: player.currentTime, playback: box(progress.querySelector('[data-hover-progress-fill]').parentElement),
        timestamp: box(progress.querySelector('[data-waveform-time]')), volume: box(document.querySelector('[data-volume-speaker="hover"]')) };
    }) : null;
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 20, y: 20 });
    const { thumb, ...overlays } = rects;
    const entries = Object.entries(overlays);
    const within = rect => rect.left >= thumb.left - 0.5 && rect.top >= thumb.top - 0.5 &&
      rect.right <= thumb.right + 0.5 && rect.bottom <= thumb.bottom + 0.5;
    const intersects = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5 &&
      Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5;
    for (const [index, [name, box]] of entries.entries()) {
      assert(box.width > 0 && box.height > 0 && within(box), `${selector} ${name} is clipped: ${JSON.stringify(rects)}`);
      for (const [other, otherBox] of entries.slice(index + 1)) {
        assert(!intersects(box, otherBox), `${selector} ${name}/${other} overlap: ${JSON.stringify(rects)}`);
      }
    }
    assert(rects.badge.left >= thumb.left + thumb.width / 2 && rects.badge.top - thumb.top <= 10, `Badge is outside upper right: ${JSON.stringify(rects)}`);
    assert(rects.format.width >= 21 && rects.format.height >= 12 && rects.format.contentWidth <= rects.format.visibleWidth,
      `Format label lost its reading space: ${JSON.stringify(rects)}`);
    if (active) {
      assert(active.duration >= 4);
      for (const name of ['playback', 'timestamp', 'volume']) {
        assert(within(active[name]) && !intersects(active[name], rects.badge), `${selector} active hover ${name} overlaps the badge: ${JSON.stringify(active)}`);
      }
    }
    geometry.push({ kind: audio ? 'audio' : 'video', rects, active });
  }
  return geometry;
}
