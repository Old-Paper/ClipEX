// 职责：用可信 CDP 鼠标事件穿越左右窗格，触发应用内整理操作。
// 输入：已验证的主页面会话、右侧素材卡及左侧目标区选择器。
// 输出：指针事件真实性、拖拽状态和放下前显示的目标目录；不覆盖外部 OLE。
import assert from 'node:assert/strict';

async function pointAt(page, selector) {
  return page.wait(`visible drag target ${selector}`, (sel) => {
    const item = document.querySelector(sel);
    if (!item) return false;
    item.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const rect = item.getBoundingClientRect();
    const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
    return rect.width && rect.height && item.contains(document.elementFromPoint(x, y)) && { x, y };
  }, selector);
}

export async function moveByDnD(page, source, target, label) {
  const from = await pointAt(page, source);
  const to = await pointAt(page, target);
  assert(from.x - to.x > 32, 'inbox card must be in the pane to the right of the target');
  const observed = 'clipexStep12ePointerEvidence';
  await page.eval((key, src, dst) => {
    const log = [];
    const observer = new AbortController();
    const record = (event) => {
      const hit = document.elementFromPoint(event.clientX, event.clientY);
      log.push({ type: event.type, trusted: event.isTrusted, pointerType: event.pointerType,
        source: hit?.closest(src) !== null && !!hit, target: hit?.closest(dst) !== null && !!hit, buttons: event.buttons });
    };
    for (const type of ['pointerdown', 'pointermove', 'pointerup']) {
      addEventListener(type, record, { capture: true, passive: true, signal: observer.signal });
    }
    window[key] = { log, observer };
  }, observed, source, target);
  const dispatch = (type, coordinates, keys = {}) => page.send('Input.dispatchMouseEvent', { type, ...coordinates, ...keys });
  const held = { button: 'left', buttons: 1 };
  const release = { button: 'left', buttons: 0, clickCount: 1 };
  let down = false, evidence;
  try {
    await dispatch('mouseMoved', from);
    await dispatch('mousePressed', from, { ...held, clickCount: 1 });
    down = true;
    await dispatch('mouseMoved', { x: from.x - 14, y: from.y }, held);
    await page.wait('right pane drag active after threshold', () => !!document.querySelector('[data-inbox-dragging]'));
    for (const ratio of [0.25, 0.5, 0.75, 1]) {
      const x = from.x + (to.x - from.x) * ratio, y = from.y + (to.y - from.y) * ratio;
      await dispatch('mouseMoved', { x, y }, held);
    }
    await page.wait(`visible ${label}`, (expected) => {
      const node = document.querySelector('[data-inbox-main-drop-target] [data-inbox-drop-indicator]');
      return node?.textContent.trim() === expected && node.getClientRects().length > 0;
    }, label);
    await dispatch('mouseReleased', to, release);
    down = false;
    evidence = await page.eval((key) => window[key].log, observed);
  } finally {
    if (down) {
      await dispatch('mouseMoved', from, held).catch(() => {});
      await dispatch('mouseReleased', from, release).catch(() => {});
    }
    await page.eval((key) => {
      window[key]?.observer.abort();
      delete window[key];
    }, observed);
  }
  assert(evidence.every(({ trusted, pointerType }) => trusted && pointerType === 'mouse'), 'unexpected untrusted pointer event');
  assert(evidence.some((event) => event.type === 'pointerdown' && event.source && event.buttons === 1), 'pointerdown never hit the inbox card');
  assert(evidence.some((event) => event.type === 'pointermove' && event.target && event.buttons === 1), 'pressed pointer never crossed to the main grid');
  assert(evidence.some((event) => event.type === 'pointerup' && event.target && event.buttons === 0), 'pointerup never hit the main grid');
  return { mode: 'app-local CDP mouse', trusted: true, label, from, to, observed: evidence.length };
}
