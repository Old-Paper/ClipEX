// 职责：收集隔离素材网上的媒体 URL，向原生端限量增量报告。
// 输入：文档创建时的私有通道令牌，当前顶层文档的 DOM 和网络事件。
// 输出：带页面地址的媒体批次及可信的一键保存请求。
function installSniffer(token) {
  'use strict';
  if (window !== window.top || !window.chrome?.webview?.postMessage) return;
  const post = window.chrome.webview.postMessage.bind(window.chrome.webview);
  const stringify = JSON.stringify;
  const bare = Object.create.bind(Object, null);
  const copy = Object.assign;
  const stripPrototype = Object.setPrototypeOf;
  const URLCtor = URL;
  const later = window.setTimeout.bind(window);
  const then = Function.prototype.call.bind(Promise.prototype.then);
  const query = Function.prototype.call.bind(Element.prototype.matches);
  const walker = document.createTreeWalker.bind(document);
  const kinds = {
    image: /\.(?:jpe?g|png|webp|gif|avif|bmp|tiff?)$/i,
    audio: /\.(?:mp3|wav|flac|m4a|aac|ogg|opus|aif[fc]?)$/i,
    video: /\.(?:mp4|webm|mov|m4v|mkv|m3u8)$/i,
  };
  const mimeExt = {
    'image/jpeg': 'jpg', 'image/png': 'png', 'image/webp': 'webp', 'image/gif': 'gif',
    'image/avif': 'avif', 'audio/mpeg': 'mp3', 'audio/wav': 'wav', 'audio/ogg': 'ogg',
    'audio/flac': 'flac', 'audio/mp4': 'm4a', 'video/mp4': 'mp4', 'video/webm': 'webm',
    'application/vnd.apple.mpegurl': 'm3u8', 'application/x-mpegurl': 'm3u8',
  };
  const maxItems = 200;
  const maxCandidates = 6;
  const batchSize = 16;
  const keep = new Map();
  const dirty = new Set();
  const roots = new Set();
  const selector = 'img, video, audio, source, a[href], script, [onclick]';
  let page = '';
  let epoch = 0;
  let routeTime = 0;
  let queued = false;
  let sending = false;
  let traversal;

  function asUrl(raw) {
    if (typeof raw !== 'string' || !raw || raw.length > 4096) return null;
    try {
      const url = new URLCtor(raw, document.baseURI);
      if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password) return null;
      url.hash = '';
      return url.href.length <= 4096 ? url : null;
    } catch { return null; }
  }

  function send(kind, items, id) {
    // 不让页面重写的 toJSON 访问或更改待发送的对象。
    const payload = copy(bare(), { page, kind, items: stripPrototype(items, null) });
    if (id) payload.id = id;
    try {
      post(token + '\n' + stringify(payload));
      return true;
    } catch { return false; }
  }

  function flush() {
    sending = false;
    route();
    const items = [];
    for (const key of dirty) {
      dirty.delete(key);
      items.push(keep.get(key).item);
      if (items.length === batchSize) break;
    }
    if (items.length) send('media', items);
    schedule();
  }

  function schedule() {
    if (sending || !dirty.size) return;
    sending = true;
    later(flush, 100);
  }

  function accept({ key, kind, name, label, variants, preview }) {
    const prior = keep.get(key);
    if (!prior && keep.size >= maxItems) return null;
    const scores = new Map(prior?.scores);
    for (const { url, score } of variants) {
      if (!scores.has(url) || scores.get(url) < score) scores.set(url, score);
    }
    const ordered = [...scores].sort((a, b) => b[1] - a[1]);
    const ranked = ordered.slice(0, maxCandidates);
    if (!ranked.length) return null;
    if (key.startsWith('pin-video:') && ranked.length === maxCandidates) {
      const hls = ordered.find(([url]) => /\.m3u8(?:\?|$)/i.test(url));
      if (hls && !ranked.includes(hls)) ranked[maxCandidates - 1] = hls;
    }
    const candidates = ranked.map(([url]) => url);
    if (key.startsWith('pin-image:')) name = new URLCtor(candidates[0]).pathname.split('/').at(-1);
    const old = prior?.item;
    preview ||= old?.preview;
    if (!old || name !== old.name || label !== old.label || preview !== old.preview ||
        old.candidates.length !== candidates.length || candidates.some((url, i) => url !== old.candidates[i])) {
      const item = copy(bare(), { key, name, kind, label, candidates: stripPrototype(candidates, null) });
      if (preview) item.preview = preview;
      keep.set(key, { item, scores: new Map(ranked) });
      dirty.add(key);
      schedule();
    } else prior.scores = new Map(ranked);
    return keep.get(key).item;
  }

  function resourceKey(raw) {
    let a = 2166136261;
    let b = 5381;
    for (let i = 0; i < raw.length; i++) {
      const c = raw.charCodeAt(i);
      a = Math.imul(a ^ c, 16777619);
      b = Math.imul(b, 33) ^ c;
    }
    return `media:${(a >>> 0).toString(36)}:${(b >>> 0).toString(36)}`;
  }

  function add(raw, hint, title = '', mime, suggestedName) {
    const url = asUrl(raw);
    if (!url) return null;
    const ext = Object.hasOwn(mimeExt, mime) ? mimeExt[mime] : null;
    const listed = Object.keys(kinds).find((type) => kinds[type].test(url.pathname));
    const kind = listed || ext && Object.keys(kinds).find((type) => kinds[type].test(`.${ext}`));
    if (!kind || hint && hint !== kind) return null;
    let name = url.pathname.split('/').at(-1) || 'media';
    try { name = decodeURIComponent(name); } catch { /* 保留编码后的名称。 */ }
    if (!listed) name = `${name}.${ext}`;
    name = name.replace(/[\u0000-\u001f\u007f/\\]/g, '_').slice(-180);
    const key = resourceKey(url.href);
    return accept({ key, kind, name: suggestedName || keep.get(key)?.item.name || name, label: title || keep.get(key)?.item.label || { image: '图片', audio: '音频', video: '视频' }[kind],
      variants: [{ url: url.href, score: 1 }], preview: kind === 'image' ? url.href : undefined });
  }

  const pin = /^(?:[a-z0-9-]+\.)?pinterest\.(?:com(?:\.(?:au|mx|br))?|co\.(?:uk|kr)|ca|de|fr|es|it|jp|nz|pt|ch|at|se|dk|ie|cl|ph|ru|vn|id)$/i.test(location.hostname)
    ? pinterestParser(asUrl, accept) : null;
  const sounds = myinstantsAdapter(asUrl, add, (id, item) => {
    if (route()) return false;
    return send('quick', [item], id);
  });

  function route() {
    if (page === location.href) return false;
    page = location.href;
    epoch++;
    routeTime = epoch === 1 ? 0 : performance.now();
    keep.clear();
    dirty.clear();
    roots.clear();
    traversal = undefined;
    sounds?.reset();
    send('media', []);
    queue(document.documentElement);
    return true;
  }

  function discovered(raw, contentType) {
    if (!raw || pin?.network(raw)) return;
    add(raw, undefined, '', contentType?.split(';', 1)[0].trim().toLowerCase());
  }

  function inspect(node) {
    if (!query(node, selector)) return;
    if (node.tagName === 'SCRIPT') { pin?.script(node); return; }
    if (pin?.dom(node)) return;
    sounds?.dom(node);
    const attr = (name) => node.getAttribute(name);
    if (node.tagName === 'IMG' && (node.naturalWidth > 0 && node.naturalWidth < 48 ||
        node.naturalHeight > 0 && node.naturalHeight < 48)) return;
    discovered(node.currentSrc);
    discovered(attr(node.tagName === 'A' ? 'href' : 'src'));
    if (node.tagName === 'IMG') discovered(attr('data-src'));
  }

  function scan() {
    queued = false;
    route();
    let budget = 450;
    while ((traversal || roots.size) && budget-- > 0) {
      if (!traversal) {
        const root = roots.values().next().value;
        roots.delete(root);
        if (!root.isConnected) continue;
        traversal = walker(root, 1);
        inspect(root);
      } else {
        const node = traversal.nextNode();
        if (node) inspect(node);
        else traversal = undefined;
      }
    }
    if (traversal || roots.size) requestScan();
  }

  function requestScan() {
    if (queued) return;
    queued = true;
    later(scan, 40);
  }

  function queue(node) {
    if (node?.nodeType !== 1 || roots.size >= 512) return;
    roots.add(node);
    requestScan();
  }

  // 网络观察不发请求，也不消费原始响应；迟于 SPA 换页的响应不进入新页面。
  function within(start, callback) {
    route();
    if (start === epoch) callback();
  }

  if (typeof window.fetch === 'function') {
    const fetch = window.fetch;
    window.fetch = function (...args) {
      route();
      const start = epoch;
      const original = fetch.apply(this, args);
      then(original, (response) => {
        try {
          within(start, () => {
            const type = response.headers.get('content-type');
            discovered(response.url, type);
            if (pin && type?.includes('json') && asUrl(response.url)?.origin === location.origin) {
              then(pin.responseJson(response, (text) => within(start, () => pin.json(text))), undefined, () => {});
            }
          });
        } catch { /* 监测失败不改变页面的 Promise。 */ }
      }, () => {});
      return original;
    };
  }

  if (typeof XMLHttpRequest === 'function') {
    const open = XMLHttpRequest.prototype.open;
    const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
    const remove = Function.prototype.call.bind(EventTarget.prototype.removeEventListener);
    const listeners = new WeakMap();
    XMLHttpRequest.prototype.open = function (...args) {
      const result = open.apply(this, args);
      route();
      const start = epoch;
      const previous = listeners.get(this);
      if (previous) remove(this, 'load', previous);
      const loaded = (event) => {
        if (!event.isTrusted) return;
        remove(this, 'load', loaded);
        try {
          within(start, () => {
            const type = this.getResponseHeader('content-type');
            discovered(this.responseURL, type);
            if (pin && type?.includes('json') && asUrl(this.responseURL)?.origin === location.origin) {
              if (this.responseType === 'json') pin.inspect(this.response);
              else if (!this.responseType || this.responseType === 'text') pin.json(this.responseText);
            }
          });
        } catch { /* 忽略不支持的响应类型。 */ }
      };
      listeners.set(this, loaded);
      listen(this, 'load', loaded);
      return result;
    };
  }

  try {
    const observer = new PerformanceObserver((list) => {
      route();
      for (const resource of list.getEntries().slice(0, 512)) {
        if (resource.startTime >= routeTime) discovered(resource.name, resource.contentType);
      }
    });
    observer.observe({ type: 'resource', buffered: true });
  } catch { /* 旧 Runtime 仍可通过其他入口观察。 */ }

  for (const method of ['pushState', 'replaceState']) {
    const navigate = history[method];
    history[method] = function (...args) {
      const result = navigate.apply(this, args);
      route();
      return result;
    };
  }
  for (const type of ['popstate', 'hashchange', 'pageshow']) window.addEventListener(type, route);
  window.addEventListener('load', (event) => queue(event.target), true);
  window.addEventListener('loadedmetadata', (event) => queue(event.target), true);
  new MutationObserver((changes) => {
    route();
    for (const change of changes) {
      if (change.type === 'attributes') queue(change.target);
      else if (change.target.tagName === 'SCRIPT') queue(change.target);
      else if (change.target.parentElement?.tagName === 'SCRIPT') queue(change.target.parentElement);
      for (const added of change.addedNodes) queue(added);
    }
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true,
    attributeFilter: ['src', 'srcset', 'href', 'data-src', 'data-srcset', 'onclick'] });
  route();
}
