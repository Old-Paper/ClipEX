// 职责：只读探测严格的证书入口，再点击一次已验证的页面控件。
// 输入：原生校验的当前 URL、动作与可选的同源证书 URL。
// 输出：证书入口描述或点击结果；不注册桥接、全局回调或新窗口。
({ page, mode, href, key, ms, limit, id, dialog: inDialog }, collectTags) => {
  if (window !== window.top || location.href !== page) return null;
  if (mode === 'result') {
    const payload = window[key] ?? null;
    if (payload !== null) delete window[key];
    return payload;
  }
  const labels = new Set(['download certificate', 'download license certificate', 'license certificate',
    'content license certificate', '下载证书', '许可证书', '下载许可证书']);
  const clean = (text) => (text ?? '').replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/g, ' ')
    .replace(/\s+/g, ' ').trim();
  const shown = (element) => !element.closest('[hidden], [inert], [aria-hidden="true"]') &&
    element.getClientRects().length > 0 && getComputedStyle(element).visibility === 'visible';
  const named = (element) => [element.textContent, element.getAttribute('aria-label')]
    .some((text) => labels.has(clean(text).toLowerCase()));
  const sameOrigin = (raw) => {
    try {
      const url = new URL(raw, location.href);
      if (url.origin === location.origin && !url.username && !url.password && !url.hash) return url;
    } catch { /* invalid URL */ }
    return null;
  };
  const pathMarker = /(?:^|[/_.-])(?:certificate|license)(?:$|[/_.-])/i;
  const dialogSelector = 'dialog, [role="dialog"], [aria-modal="true"], .modal, [class*="modal" i]';
  const downloadText = /\bnice one\b|\bcontent id\b|\bthanks\b|(?:音乐|音效|图片|视频)来自|由\s*.+?\s*提供|感谢/i;
  const attribution = /\b(?:by|thanks)\b|(?:音乐|音效|图片|视频)来自|由\s*.+?\s*提供|感谢/i;
  const chineseCredit = /^(?:(?:音乐|音效|图片|视频)来自\s*[:：]?\s*(.+?)|由\s*(.+?)\s*提供|感谢\s*[:：]?\s*(.+?))[。！!]?$/;
  const userPath = /^\/(?:[a-z]{2,5}(?:-(?:[a-z]{2}|[a-z]{4}))?\/)?users\/[^/]+\/?$/i;
  const text = (element) => clean(element?.innerText ?? element?.textContent);
  const userLinks = (node) => Array.from(node.querySelectorAll('a[href]')).slice(0, 512)
    .filter((link) => shown(link) && userPath.test(sameOrigin(link.href)?.pathname ?? ''));
  const isDownload = (node) => {
    const value = text(node);
    if (/\bnice one\b|\bcontent id\b/i.test(value)) return true;
    return Array.from(node.querySelectorAll('a[href], button')).slice(0, 512)
      .some((control) => shown(control) && named(control)) ||
      Array.from(node.querySelectorAll('p,h1,h2,h3,h4,[role="heading"]')).slice(0, 128)
        .some((line) => shown(line) && chineseCredit.test(text(line))) ||
      (attribution.test(value) && userLinks(node).length > 0);
  };
  const dialog = Array.from(document.querySelectorAll(dialogSelector)).slice(0, 128).reverse()
    .find((node) => shown(node) && isDownload(node)) ??
    Array.from(document.querySelectorAll('h1,h2,h3,h4,[role="heading"],p')).slice(0, 512)
      .filter((node) => shown(node) && text(node).length < 240 && downloadText.test(text(node)))
      .map((heading) => {
        for (let node = heading.parentElement, i = 0; node && i < 6 && node !== document.body;
          node = node.parentElement, i++) {
          if (shown(node) && (node.matches(dialogSelector) || getComputedStyle(node).position === 'fixed') &&
              isDownload(node)) return node;
        }
        return null;
      }).find(Boolean);
  const collect = (scope) => {
    const scoped = scope === dialog;
    const outside = (element) => scoped || !dialog?.contains(element);
    const anchors = Array.from(scope.querySelectorAll('a[href]')).slice(0, 512).filter(outside);
    const routes = anchors.flatMap((link) => {
      if (!shown(link) || link.hasAttribute('ping')) return [];
      const url = sameOrigin(link.href);
      const labeled = named(link);
      return url && pathMarker.test(url.pathname) ? [{ href: url.href, dialog: scoped, labeled }] : [];
    }).sort((a, b) => Number(b.labeled) - Number(a.labeled)).slice(0, 7);
    const buttons = Array.from(scope.querySelectorAll('button')).slice(0, 256).filter((button) =>
      outside(button) && shown(button) && named(button) && !button.disabled && !button.matches('[aria-disabled="true"]') &&
      (!button.form || button.type === 'button'));
    const button = buttons.length === 1 ? buttons[0] : null;
    const declared = button?.hasAttribute('data-href') && sameOrigin(button.getAttribute('data-href'));
    if (declared) routes.push({ href: declared.href, dialog: scoped, labeled: true });
    const clickable = button && !button.hasAttribute('data-href') ? button : null;
    if (clickable) routes.push({ href: '', dialog: scoped, labeled: true });
    return { anchors, routes, clickable };
  };
  const local = dialog ? collect(dialog) : null;
  const fallback = mode === 'probe' || !inDialog ? collect(document) : null;
  const routes = mode === 'probe' ? [...(local?.routes ?? []), ...(fallback?.routes ?? [])]
    : (inDialog ? local : fallback)?.routes ?? [];
  if (mode === 'link' && routes.some((route) => route.href === href && route.dialog === !!inDialog)) {
    const endpoint = new URL(href);
    if (endpoint.origin !== location.origin || endpoint.hash || endpoint.username || endpoint.password) return false;
    (async () => {
      try {
        const response = await fetch(endpoint.href, {
          method: 'GET', mode: 'same-origin', credentials: 'same-origin', redirect: 'error',
          cache: 'no-store', signal: AbortSignal.timeout(ms),
        });
        if (!response.ok || response.url !== endpoint.href || !response.body ||
            Number(response.headers.get('content-length')) > limit ||
            /(?:text\/html|application\/pdf|application\/json)/i.test(response.headers.get('content-type') ?? '')) return;
        const reader = response.body.getReader();
        let size = 0;
        let bytes = '';
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          size += value.length;
          if (size > limit) { void reader.cancel(); return; }
          for (let i = 0; i < value.length; i += 8192) {
            bytes += String.fromCharCode(...value.subarray(i, i + 8192));
          }
        }
        if (bytes && location.href === page) {
          Object.defineProperty(window, key, { value: btoa(bytes), configurable: true });
          setTimeout(() => { delete window[key]; }, ms);
        }
      } catch { /* Missing, blocked, and invalid automatic results are silent. */ }
    })();
    return true;
  }
  if (mode === 'button') {
    const button = (inDialog ? local : fallback)?.clickable;
    if (!button) return false;
    button.click();
    return true;
  }
  if (mode !== 'probe') return null;
  const tags = collectTags && id ? collectTags(document, page, id) : {};
  if (!local) return { routes, ...tags };
  const { anchors } = local;
  const credit = /\b(?:music|sound effects?|photo|video|image|illustration|vector)\s+by\s+(.+?)\s+from\s+pixabay\b/i;
  const thanks = /\b(?:say\s+)?['‘’"]?thanks['‘’"]?\s+to\s+(.+?)(?:!|$)/i;
  const users = userLinks(dialog).filter((link) => text(link));
  const bylineUser = users.find((link) => attribution.test(text(link.parentElement)));
  const lines = Array.from(dialog.querySelectorAll('p,h1,h2,h3,h4,[role="heading"]')).slice(0, 128)
    .filter(shown).map(text);
  lines.push(...(dialog.innerText ?? dialog.textContent ?? '').split(/\r?\n/).slice(0, 128).map(clean));
  const localizedCredit = lines.map((line) => line.match(chineseCredit)?.slice(1).find(Boolean)).find(Boolean);
  const author = text(bylineUser) || localizedCredit || text(dialog).match(credit)?.[1] ||
    lines.map((line) => line.match(thanks)?.[1]).find(Boolean) || (users.length === 1 ? text(users[0]) : '');
  const detailPath = /^\/(?:(?!(?:music|gifs|users)\/)[a-z]{2,5}(?:-(?:[a-z]{2}|[a-z]{4}))?\/)?(?:music|sound-effects|photos|videos|illustrations|vectors|images|gifs)\/[^/]+-([0-9]+)\/?$/i;
  const details = [...new Set(anchors.filter(shown).flatMap((link) => {
    const url = sameOrigin(link.href);
    const linkId = url?.pathname.match(detailPath)?.[1];
    if (!linkId || (id && linkId !== id)) return [];
    url.search = '';
    return [url.href];
  }))];
  return { author: Array.from(clean(author)).slice(0, 256).join(''),
    source_url: details.length === 1 ? details[0] : '', routes, ...tags };
}
