// 职责：在根层定位非交互 Pin 回执，不写原站卡片、不拦截原站输入。
// 输入：扫描到的卡片、点击时验证过的稳定媒体身份及本页状态机。
// 输出：卡片换壳、滚动或悬停离开后仍贴在对应可见卡上的状态标签。
function pinReceipts(identify, keyOf, feedback) {
  const overlays = new Map();
  const create = document.createElement.bind(document);
  const frame = window.requestAnimationFrame.bind(window);
  let queued = false;
  function discard(card) {
    overlays.get(card)?.host.remove();
    overlays.delete(card);
  }
  function redraw(card) {
    if (!card.isConnected) { discard(card); return; }
    const key = keyOf(identify(card));
    const value = key && feedback.get(key);
    if (!value || value.state === 'idle') { discard(card); return; }
    const rect = card.getBoundingClientRect();
    const visible = rect.width && rect.height && rect.right > 0 && rect.bottom > 0 && rect.top < innerHeight && rect.left < innerWidth;
    let overlay = overlays.get(card);
    if (!overlay) {
      if (overlays.size >= 250) return;
      const host = create('span');
      host.setAttribute('data-clipex-control', 'pin-receipt');
      Object.assign(host.style, { position: 'fixed', pointerEvents: 'none', zIndex: '2147483646', left: '0', top: '0' });
      const label = create('span');
      label.setAttribute('role', 'status');
      Object.assign(label.style, { display: 'block', background: '#383048', color: 'white', borderRadius: '.5em',
        padding: '.3em .6em', font: '14px/1.4 sans-serif', overflowWrap: 'anywhere' });
      host.attachShadow({ mode: 'closed' }).appendChild(label);
      overlay = { host, label };
      overlays.set(card, overlay);
    }
    const { host, label } = overlay;
    if (!host.isConnected) document.documentElement.appendChild(host);
    const text = value.state === 'failed' ? `保存失败：${value.message || '未能保存，请重试。'}` : quickCaption[value.state];
    if (label.textContent !== text) label.textContent = text;
    host.setAttribute('aria-label', text);
    host.setAttribute('data-clipex-state', value.state);
    host.style.display = visible ? 'block' : 'none';
    if (visible) {
      const width = Math.max(20, Math.min(rect.width - 8, innerWidth - 8, 280));
      host.style.maxWidth = `${width}px`;
      const x = Math.max(4, Math.min(rect.left + 4, innerWidth - width - 4));
      const y = Math.max(4, Math.min(rect.top + 4, rect.bottom - host.getBoundingClientRect().height - 4));
      host.style.transform = `translate(${x}px, ${y}px)`;
    }
  }
  function schedule() {
    if (!queued && overlays.size) {
      queued = true;
      frame(() => { queued = false; for (const card of overlays.keys()) redraw(card); });
    }
  }
  return { redraw, schedule, reset() { for (const card of overlays.keys()) discard(card); } };
}
