// 职责：为当前位置的 Pinterest 卡片提供唯一独立直下控件。
// 输入：Pin 容器、当前 DOM 媒体身份、解析器索引及桥就绪状态。
// 输出：根节点的 Shadow 浮钮、明确主项与点击时复验的同卡素材。
function pinterestQuick(parser, feedback, route, changed) {
  const call = Function.prototype.call;
  const listen = call.bind(EventTarget.prototype.addEventListener);
  const path = call.bind(Event.prototype.composedPath);
  const closest = call.bind(Element.prototype.closest);
  const shadowOf = call.bind(Element.prototype.attachShadow);
  const create = document.createElement.bind(document);
  const prevent = call.bind(Event.prototype.preventDefault);
  const stop = call.bind(Event.prototype.stopImmediatePropagation);
  const later = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const raf = window.requestAnimationFrame.bind(window);
  const selector = '[data-test-id="pin-closeup-image"], [data-test-id="pin-closeup"], [data-test-id="pin"], [data-grid-item], [data-pin-id]';
  const linkId = (raw) => /^\/pin\/(\d{1,32})(?:\/|$)/.exec(raw || '')?.[1];
  let target, host, button, status, removing, scheduled;
  let states = new WeakMap();
  let displayed, active;

  function identify(card, expected) {
    if (!card?.isConnected) return null;
    const ids = new Set();
    const declared = card.getAttribute('data-pin-id');
    if (/^[0-9]{1,32}$/.test(declared || '')) ids.add(declared);
    const outer = closest(card, 'a[href^="/pin/"]');
    for (const anchor of [outer, ...card.querySelectorAll('a[href^="/pin/"]')].slice(0, 24)) {
      if (!anchor) continue;
      const owner = closest(anchor, selector);
      if (owner && owner !== card && card.contains(owner)) continue;
      const id = linkId(anchor.getAttribute('href'));
      if (id) ids.add(id);
    }
    const closeup = card.matches('[data-test-id="pin-closeup-image"], [data-test-id="pin-closeup"]');
    const pagePin = expected || linkId(location.pathname);
    if (ids.size > 1 || expected && (!closeup && !ids.has(expected) || ids.size && !ids.has(expected))) return null;
    const id = ids.values().next().value || (closeup ? pagePin : undefined);
    const known = parser.primary(id);
    const videos = [...card.querySelectorAll('video, video source')].filter((node) => closest(node, selector) === card);
    const kind = videos.length ? 'video' : 'image';
    const hashes = new Map();
    for (const node of videos.length ? videos.slice(0, 20) : [...card.querySelectorAll('img')].slice(0, 20)) {
      if (closest(node, selector) !== card || /avatar|icon|placeholder|头像/i.test(node.getAttribute('alt') || '') ||
          closest(node, '[data-test-id*="avatar" i], [data-test-id*="icon" i]') ||
          [node.naturalWidth, node.naturalHeight].some((size) => size > 0 && size < 120)) continue;
      const raw = node.currentSrc || node.getAttribute('src') || node.getAttribute('data-src');
      const hash = parser.identity(raw, kind);
      if (hash) hashes.set(hash, raw);
    }
    if (hashes.size > 1) return null;
    const [hash, raw] = hashes.entries().next().value || [];
    if (known && (kind === known.kind && (!hash || hash === known.media_hash) ||
        kind === 'image' && known.kind === 'video' && hash && parser.hasImage(id, hash))) return { item: known, id, hash };
    const matched = hash && (parser.byHash(kind, hash, id) || kind === 'image' && parser.image(raw));
    return matched ? { item: matched, id, hash } : null;
  }

  function primary() {
    const id = linkId(location.pathname);
    if (!id) {
      const current = active && identify(active.card);
      return same(current, active?.identity) ? current.item : null;
    }
    const found = new Map();
    for (const card of [...document.querySelectorAll('[data-test-id="pin-closeup-image"], [data-test-id="pin-closeup"], [data-pin-id]')].slice(0, 80)) {
      const item = identify(card, id)?.item;
      if (item) found.set(item.key, item);
    }
    return found.size === 1 ? found.values().next().value : null;
  }

  const same = (a, b) => a && b && a.item.key === b.item.key && a.id === b.id && a.hash === b.hash;
  function render() {
    const record = target && states.get(target);
    const { state = 'idle', message } = same(displayed, record?.identity) ? record : {};
    button.textContent = { idle: '↓ 保存', downloading: '下载中…', saved: '✓ 已保存', failed: '保存失败，重试' }[state];
    button.disabled = !displayed || !feedback.enabled() || state === 'downloading' || state === 'saved';
    status.textContent = state === 'failed' ? message || '未能保存素材，请检查素材网与入库目录后重试。' : '';
  }

  function mount() {
    if (host?.isConnected) return;
    if (!host) {
      host = create('span');
      Object.assign(host.style, { position: 'fixed', display: 'none', zIndex: '2147483647', pointerEvents: 'none', top: '0', left: '0' });
      const shadow = shadowOf(host, { mode: 'closed' });
      button = create('button');
      button.type = 'button';
      button.setAttribute('aria-label', '保存 Pin 到 ClipEX');
      Object.assign(button.style, { pointerEvents: 'auto', color: 'white', background: '#383048', border: '0',
        borderRadius: '1rem', padding: '0.5em 0.9em', cursor: 'pointer' });
      status = create('span');
      status.setAttribute('role', 'status');
      Object.assign(status.style, { display: 'block', color: '#fff', background: '#383048', maxWidth: '14em' });
      shadow.append(button, status);
      listen(shadow, 'pointerover', () => cancel(removing));
      listen(shadow, 'pointerout', hideLater);
      listen(shadow, 'click', click, true);
    }
    document.documentElement.appendChild(host);
  }

  function update() {
    scheduled = false;
    if (route() || !target?.isConnected) { hide(); return; }
    const rect = target.getBoundingClientRect();
    if (!rect.width || !rect.height || rect.right <= 0 || rect.bottom <= 0 || rect.left >= innerWidth || rect.top >= innerHeight) {
      hide(); return;
    }
    mount();
    displayed = identify(target);
    host.style.display = 'block';
    const x = Math.max(4, Math.min(rect.right - 120, innerWidth - 130));
    const y = Math.max(4, Math.min(rect.top + 8, innerHeight - 45));
    host.style.transform = `translate(${x}px, ${y}px)`;
    render();
  }

  function schedule() {
    if (target && !scheduled) { scheduled = true; raf(update); }
  }

  function click(event) {
    if (!event.isTrusted || path(event)[0] !== button || route() || !feedback.enabled()) return;
    prevent(event);
    stop(event);
    const card = target;
    const identity = identify(card);
    if (!same(identity, displayed)) { schedule(); return; }
    const before = states.get(card);
    if (same(before?.identity, identity) && ['downloading', 'saved'].includes(before.state)) return;
    feedback.start(identity.item, (state, message) => {
      if (!same(identify(card), identity)) return;
      states.set(card, { identity, state, message });
      if (target === card && same(displayed, identity)) render();
    });
  }

  function hide() {
    cancel(removing);
    if (host) host.style.display = 'none';
    target = displayed = undefined;
  }

  function hideLater() { cancel(removing); removing = later(hide, 150); }
  listen(window, 'pointerover', (event) => {
    const node = path(event)[0];
    if (node === host) { cancel(removing); return; }
    const card = node instanceof Element && closest(node, selector);
    if (!card) { hideLater(); return; }
    cancel(removing);
    if (target !== card) displayed = undefined;
    target = card;
    schedule();
  }, true);
  listen(window, 'click', (event) => {
    if (!event.isTrusted || route()) return;
    const node = path(event)[0];
    if (!(node instanceof Element) || node === host) return;
    const card = closest(node, selector);
    const identity = node.tagName === 'VIDEO' && card && identify(card);
    active = identity?.item.kind === 'video' ? { card, identity } : undefined;
    changed();
  }, true);
  listen(window, 'pointerout', hideLater, true);
  listen(window, 'scroll', schedule, true);
  listen(window, 'resize', schedule);
  return { primary, reset() { hide(); active = undefined; states = new WeakMap(); }, update: schedule };
}
