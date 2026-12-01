// 职责：识别 MyInstants 音效并为每张卡片增加一键保存按钮。
// 输入：同源 MP3 地址、卡片 DOM、可信用户点击与原生保存状态。
// 输出：音效候选及单条快速保存消息；不触发页面原有播放操作。
function myinstantsAdapter(asUrl, add, quick) {
  const origin = location.origin;
  const allowed = location.protocol === 'https:' && !location.port &&
    ['myinstants.com', 'www.myinstants.com'].includes(location.hostname);
  if (!allowed) return null;

  const controls = new WeakMap();
  const links = new WeakMap();
  const cards = new WeakMap();
  const pending = new Map();
  const own = WeakMap.prototype.get.bind(controls);
  const targetOf = Object.getOwnPropertyDescriptor(Event.prototype, 'target').get;
  const target = Function.prototype.call.bind(targetOf);
  const prevent = Function.prototype.call.bind(Event.prototype.preventDefault);
  const stop = Function.prototype.call.bind(Event.prototype.stopImmediatePropagation);
  let serial = 0;
  let generation = 0;
  const captions = { idle: '↓ 保存', downloading: '下载中…', saved: '已保存', failed: '保存失败，重试' };
  const cardSelector = '.instant, .instant-card, [data-instant-id], #instant-page';
  const mediaSelector = '[onclick], a[href], audio[src], source[src]';
  const sourcePath = /^\/media\/sounds\/[^/\\]+\.mp3$/i;

  function mp3(raw) {
    const url = asUrl(raw);
    if (url?.origin !== origin || !sourcePath.test(url.pathname) || /%(?:2f|5c|00)/i.test(url.pathname)) return null;
    return `${url.origin}${url.pathname}`;
  }

  function sound(node) {
    const inline = node.getAttribute('onclick');
    const match = inline?.match(/(?:^|[;\s])(?:return\s+)?(?:window\.)?play\s*\(\s*(['"])([^'"]{1,2048})\1/);
    if (match) return mp3(match[2]);
    return mp3(node.getAttribute(node.tagName === 'A' ? 'href' : 'src'));
  }

  function show(record, state) {
    record.state = state;
    if (record.nativeLink) return;
    record.button.textContent = captions[state];
    record.button.disabled = state === 'downloading' || state === 'saved';
  }

  function dom(node) {
    if (!node.matches(mediaSelector)) return;
    const url = sound(node);
    if (!url) return;
    const card = node.closest(cardSelector);
    const heading = card?.querySelector('.instant-link, .instant-title, h1, h2') ?? document.querySelector('main h1, article h1');
    const text = heading?.textContent || '';
    const title = text.trim().slice(0, 150);
    const stem = title.replace(/[\u0000-\u001f\u007f<>:"/\\|?*]/g, '_').replace(/\.{2,}/g, '.').replace(/\.mp3$/i, '').replace(/^[. ]+|[. ]+$/g, '');
    const item = add(url, 'audio', title, undefined, stem ? `${stem}.mp3` : undefined);
    if (!item) return;
    if (node.tagName === 'A' && mp3(node.getAttribute('href')) === url) links.set(node, { item, generation, url });
    const box = card || (node.tagName === 'SOURCE' ? node.parentElement?.parentElement : node.parentElement);
    if (!box) return;
    const previous = cards.get(box);
    if (previous?.button.isConnected && previous.generation === generation) {
      if (previous.item.key !== item.key && previous.state !== 'downloading') {
        previous.item = item;
        show(previous, 'idle');
      }
      return;
    }
    previous?.button.remove();
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'clipex-save-sound';
    button.setAttribute('aria-label', '保存音效到 ClipEX');
    button.setAttribute('aria-live', 'polite');
    button.style.marginInlineStart = '0.4em';
    const record = { button, item, generation };
    cards.set(box, record);
    controls.set(button, record);
    show(record, 'idle');
    box.appendChild(button);
  }

  // 捕获阶段早于站点处理；只认实际创建的按钮，不认网页仿制的 class 或属性。
  window.addEventListener('click', (event) => {
    if (!event.isTrusted) return;
    const node = target(event);
    const anchor = node?.closest?.('a[href]');
    const link = anchor && links.get(anchor);
    let record = own(node);
    if (!record && link?.generation === generation && mp3(anchor.getAttribute('href')) === link.url) {
      const box = anchor.closest(cardSelector) || anchor.parentElement;
      record = cards.get(box);
      if (!record || record.item.key !== link.item.key) {
        record = { button: anchor, item: link.item, generation, state: 'idle', nativeLink: true };
      }
    }
    if (!record || record.generation !== generation) return;
    prevent(event);
    stop(event);
    if (record.state === 'downloading' || record.state === 'saved' || pending.size >= 12) return;
    const id = `sound-${++serial}`;
    pending.set(id, record);
    show(record, 'downloading');
    if (!quick(id, record.item)) {
      pending.delete(id);
      show(record, 'failed');
    }
  }, true);

  window.addEventListener('clipex:sniffer-status', ({ detail }) => {
    if (!detail || typeof detail.id !== 'string') return;
    const record = pending.get(detail.id);
    if (!record) return;
    if (detail.state === 'downloading') return;
    if (detail.state !== 'failed' && detail.state !== 'saved') return;
    pending.delete(detail.id);
    show(record, detail.state);
  });

  return {
    dom,
    reset() {
      generation++;
      pending.clear();
    },
  };
}
