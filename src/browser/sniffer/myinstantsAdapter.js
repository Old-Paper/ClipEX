// 职责：识别 MyInstants 卡片音效与详情原站下载链接。
// 输入：同源 MP3、动态卡片及受握手和真实输入约束的保存通道。
// 输出：每卡一个独立按钮、原位中文结果及详情主素材。
function myinstantsAdapter(asUrl, add, feedback, primary, route) {
  const origin = location.origin;
  if (location.protocol !== 'https:' || location.port ||
      !['myinstants.com', 'www.myinstants.com'].includes(location.hostname)) return null;

  const cards = new WeakMap();
  const controls = new WeakMap();
  const mounts = new Set();
  const own = WeakMap.prototype.get.bind(controls);
  const call = Function.prototype.call;
  const path = call.bind(Event.prototype.composedPath);
  const prevent = call.bind(Event.prototype.preventDefault);
  const stop = call.bind(Event.prototype.stopImmediatePropagation);
  const listen = call.bind(EventTarget.prototype.addEventListener);
  const closest = call.bind(Element.prototype.closest);
  const matches = call.bind(Element.prototype.matches);
  const attr = call.bind(Element.prototype.getAttribute);
  const shadowOf = call.bind(Element.prototype.attachShadow);
  const create = document.createElement.bind(document);
  const cardSelector = '.instant, .instant-card, [data-instant-id]';
  const detailSelector = '#instant-page, #content';
  const playSelector = '.small-button, #instant-page-button-element';
  const sourceSelector = `${playSelector}, [onclick], a[href], audio[src], source[src]`;
  const playCall = /(?:^|[;\s])(?:return\s+)?(?:window\.)?play\s*\(\s*(?:'((?:\\['"]|[^'\\]){1,2048})'|"((?:\\['"]|[^"\\]){1,2048})")\s*[,)]/;
  const captions = { idle: '↓ 保存', downloading: '下载中…', saved: '✓ 已保存', failed: '保存失败，重试' };
  let detailRecord;

  function mp3(raw) {
    if (typeof raw !== 'string' || /[\u0000-\u001f\u007f\\]/.test(raw) || /%(?:0[0-9a-f]|1[0-9a-f]|7f|2e|25|2f|5c)/i.test(raw.split(/[?#]/, 1)[0])) return null;
    if (/(?:^|\/)\.{1,2}(?:\/|$)/.test(raw.split(/[?#]/, 1)[0])) return null;
    const url = asUrl(raw);
    return url?.origin === origin && /^\/media\/sounds\/[^/\\]+\.mp3$/i.test(url.pathname) ? url.href : null;
  }

  function sound(node) {
    if (matches(node, playSelector)) {
      const declared = mp3(attr(node, 'data-url'));
      if (declared) return declared;
    }
    for (const name of ['onclick', 'onmousedown']) {
      if (name === 'onmousedown' && !matches(node, playSelector)) break;
      const found = attr(node, name)?.match(playCall);
      if (found) {
        const url = mp3((found[1] ?? found[2]).replace(/\\(['"])/g, '$1'));
        if (url) return url;
      }
    }
    return mp3(attr(node, node.tagName === 'A' ? 'href' : 'src'));
  }

  function show(record, state, message = '') {
    record.state = state;
    record.button.textContent = captions[state];
    record.button.disabled = !feedback.enabled() || state === 'downloading' || state === 'saved';
    record.status.textContent = state === 'failed'
      ? message || '未能保存音效，请检查素材网与入库目录后重试。'
      : '';
  }

  function resolve(node) {
    if (!matches(node, sourceSelector)) return null;
    const actions = closest(node, '#instant-page-extra-buttons-container');
    const detail = (node.id === 'instant-page-button-element' || actions) && closest(node, detailSelector);
    const card = detail ? null : closest(node, cardSelector);
    if (!detail && !card) return null;
    const mount = (detail && (actions || detail.querySelector('#instant-page-extra-buttons-container'))) || detail || card;
    const original = detail ? mount.querySelector('a[download]') : null;
    const detailPlay = detail && detail.querySelector('#instant-page-button-element');
    if (detail && node !== detailPlay && node !== original) return null;
    const official = mp3(original && attr(original, 'href'));
    const url = detail ? official || detailPlay && sound(detailPlay) : sound(node);
    if (!url) return null;
    const heading = detail ? detail.querySelector('#instant-page-title') : card.querySelector('.instant-link, .instant-title, h1, h2');
    const title = (heading?.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 150);
    const stem = title.replace(/[\u0000-\u001f\u007f<>:"/\\|?*]/g, '_').replace(/\.{2,}/g, '.')
      .replace(/\.mp3$/i, '').replace(/^[. ]+|[. ]+$/g, '');
    const item = add(url, 'audio', title, undefined, stem ? `${stem}.mp3` : undefined, true);
    if (!item) return null;
    if (detail) primary(item);
    if (detail && !official) return null; // 试听可作主项，保存按钮须等原站下载链接。
    return { scope: detail || card, mount, item, source: node, original, detail };
  }

  function remove(record) {
    mounts.delete(record);
    cards.delete(record.scope);
    controls.delete(record.button);
    record.host.remove();
    if (detailRecord === record) { detailRecord = null; primary(null); }
  }

  function prune() {
    for (const record of mounts) if (!record.scope.isConnected || !record.host.isConnected) remove(record);
    if (detailRecord && !detailRecord.source.isConnected) {
      const next = detailRecord.scope.querySelector('#instant-page-button-element');
      if (next) dom(next);
      else remove(detailRecord);
    }
  }

  function dom(node) {
    const current = resolve(node);
    if (!current) return null;
    const previous = cards.get(current.scope);
    if (previous && previous.item.key === current.item.key && previous.host.isConnected) {
      Object.assign(previous, current);
      if (previous.host.parentElement !== current.mount) current.mount.appendChild(previous.host);
      return previous;
    }
    if (previous) remove(previous);
    if (mounts.size >= 250) prune();
    if (mounts.size >= 250) return null;
    const host = create('span');
    host.style.marginInlineStart = '0.4em';
    const shadow = shadowOf(host, { mode: 'closed' });
    const button = create('button');
    button.type = 'button';
    button.setAttribute('aria-label', '保存音效到 ClipEX');
    const status = create('span');
    status.setAttribute('role', 'status');
    status.style.display = 'block';
    const record = { ...current, host, button, status };
    cards.set(current.scope, record);
    controls.set(button, record);
    mounts.add(record);
    if (current.detail) { detailRecord = record; primary(current.item); }
    show(record, 'idle');
    listen(shadow, 'click', (event) => click(event, button), true);
    shadow.append(button, status);
    current.mount.appendChild(host);
    return record;
  }

  function click(event, button) {
    if (!event.isTrusted || route() || !feedback.enabled()) return;
    const source = path(event)[0];
    if (!(source instanceof Element)) return;
    const owned = button && own(button);
    const anchor = !button && closest(source, 'a[href]');
    let record = owned || anchor && mp3(attr(anchor, 'href')) && dom(anchor);
    if (!record || !record.scope.isConnected || !record.host.isConnected || button && source !== button) return;
    prevent(event);
    stop(event);
    if (record.state === 'downloading' || record.state === 'saved') return;
    const current = record.detail ? record.original : record.source;
    if (record.detail && (!current?.isConnected || !mp3(attr(current, 'href')) || !current.hasAttribute('download'))) {
      show(record, 'failed', '未找到有效的原站 MP3 下载链接，请刷新页面后重试。');
      return;
    }
    if (!current?.isConnected || !(record = dom(current))) return;
    feedback.start(record.item, (state, message) => {
      if (own(record.button) === record && record.host.isConnected) show(record, state, message);
    });
  }

  listen(window, 'click', (event) => click(event), true);
  return { dom, mp3, prune,
    ready() { for (const record of mounts) show(record, record.state); },
    reset() { for (const record of mounts) remove(record); },
  };
}
