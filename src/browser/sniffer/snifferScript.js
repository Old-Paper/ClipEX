// 职责：编排 document-start 的 DOM、网络和站点专用观测。
// 输入：闭包内原生桥、本顶层页面的媒体及实际交互。
// 输出：当前页有界候选、明确主媒体和可独立校验的直下请求。
function installSniffer({ observe, primary, quick, status }) {
  const URLCtor = URL;
  const later = window.setTimeout.bind(window);
  const then = Function.prototype.call.bind(Promise.prototype.then);
  const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
  const matches = Function.prototype.call.bind(Element.prototype.matches);
  const walker = document.createTreeWalker.bind(document);
  const now = performance.now.bind(performance);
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
  const roots = new Set();
  const selector = 'img, video, audio, source, a[href], script, [onclick], [onmousedown], [data-url]';
  let page = '';
  let epoch = 0;
  let routeTime = 0;
  let queued = false;
  let sending = false;
  let ready = false;
  let lastPrimary;
  let traversal;

  function asUrl(raw) {
    if (typeof raw !== 'string' || !raw || raw.length > 4096 || /[\u0000-\u001f\u007f]/.test(raw)) return null;
    try {
      const url = new URLCtor(raw, document.baseURI);
      if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password) return null;
      url.hash = '';
      return url.href.length <= 4096 ? url : null;
    } catch { return null; }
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

  const store = primaryMedia(resourceKey, schedule);
  function add(raw, hint, title = '', mime, suggestedName, standalone, role) {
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
    const previous = store.get(key);
    return store.accept({ key, kind, name: suggestedName || previous?.name || name,
      label: title || previous?.label || { image: '图片', audio: '音频', video: '视频' }[kind],
      variants: [{ url: url.href, score: 1 }], preview: kind === 'image' ? url.href : undefined, role }, standalone);
  }

  const pinHost = /^(?:[a-z\d-]+\.)*pinterest\.(?:com(?:\.(?:au|mx|br))?|co\.(?:uk|kr)|ca|de|fr|es|it|jp|nz|pt|ch|at|se|dk|ie|cl|ph|ru|vn|id)$/i;
  const pin = location.protocol === 'https:' && !location.port && pinHost.test(location.hostname)
    ? pinterestParser(asUrl, store.accept, resourceKey) : null;
  const actions = quickFeedback((id, item) => !route() && ready && quick(id, item),
    (id) => !route() && ready && status(id), (key) => { sounds?.refresh(key); pinQuick?.refresh(key); });
  listen(window, 'visibilitychange', actions.recover, true);
  listen(window, 'pageshow', actions.recover);
  listen(window, 'focus', actions.recover);
  const sounds = myinstantsAdapter(asUrl, add, actions, store.audioDetail, route);
  const pinQuick = pin && pinterestQuick(pin, actions, route, schedule);

  function flush() {
    sending = false;
    if (route() || !ready) return;
    const current = sounds ? store.audio() : pinQuick?.primary();
    const items = store.drain(6);
    if (items.length) observe(items);
    if (store.dirty.size) { schedule(); return; }
    const key = current && store.get(current.key) ? current.key : null;
    if (key !== lastPrimary) { lastPrimary = key; primary(key); }
  }

  function schedule() {
    if (!ready || sending) return;
    sending = true;
    later(flush, 30);
  }

  function reset() {
    ready = false;
    lastPrimary = undefined;
    epoch++;
    routeTime = epoch === 1 ? 0 : now();
    actions.reset();
    store.route();
    pin?.reset();
    pinQuick?.reset();
    sounds?.reset();
    roots.clear();
    traversal = undefined;
  }

  function route() {
    const next = location.href.split('#', 1)[0];
    if (page === next) return false;
    page = next;
    reset();
    queue(document.documentElement);
    return true;
  }

  function discovered(raw, contentType) {
    if (!raw) return;
    if (pin) { pin.network(raw); return; }
    add(raw, undefined, '', contentType?.split(';', 1)[0].trim().toLowerCase());
  }

  function inspect(node) {
    pinQuick?.inspect(node);
    if (!matches(node, selector)) return;
    if (node.tagName === 'SCRIPT') { pin?.script(node); return; }
    if (pin) { pin.dom(node); return; }
    sounds?.dom(node);
    if (node.tagName === 'IMG' && [node.naturalWidth, node.naturalHeight].some((n) => n > 0 && n < 48)) return;
    discovered(node.currentSrc);
    discovered(node.getAttribute(node.tagName === 'A' ? 'href' : 'src'));
    if (node.tagName === 'IMG') discovered(node.getAttribute('data-src'));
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
    sounds?.prune();
    pinQuick?.update();
    schedule();
  }

  function requestScan() {
    if (!queued) { queued = true; later(scan, 40); }
  }
  function queue(node) {
    if (node?.nodeType !== 1 || roots.size >= 512) return;
    roots.add(node);
    requestScan();
  }

  snifferNetwork({ route, generation: () => epoch, since: () => routeTime, discover: discovered, pin, asUrl, then });
  if (sounds) myinstantsPlayback({ mp3: sounds.mp3, played: (raw) => add(raw, 'audio', '', '', '', true, 'played'), route, generation: () => epoch, then });
  for (const method of ['pushState', 'replaceState']) {
    const navigate = history[method];
    history[method] = function (...args) { const result = navigate.apply(this, args); route(); return result; };
  }
  for (const type of ['popstate', 'pageshow']) listen(window, type, route);
  for (const type of ['load', 'loadedmetadata']) listen(window, type, (event) => queue(event.target), true);
  new MutationObserver((changes) => {
    route();
    for (const change of changes) {
      if (change.type === 'attributes' || change.target.tagName === 'SCRIPT') queue(change.target);
      else if (change.target.parentElement?.tagName === 'SCRIPT') queue(change.target.parentElement);
      for (const added of change.addedNodes) queue(added);
    }
    if (sounds || pinQuick) requestScan();
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true,
    attributeFilter: ['src', 'srcset', 'href', 'download', 'data-src', 'data-srcset', 'onclick', 'onmousedown', 'data-url', 'data-pin-id'] });
  route();
  return { ready(allow) { route(); ready = true; actions.ready(allow); sounds?.ready(); pinQuick?.update(); schedule(); },
    reset() { reset(); queue(document.documentElement); }, feedback: actions.feedback };
}
