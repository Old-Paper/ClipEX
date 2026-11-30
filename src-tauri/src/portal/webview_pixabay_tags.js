// 职责：只从目标 Pixabay 卡片或单条详情读取原生标签。
// 输入：活 DOM 或惰性 HTML 片段、可信的页 URL 与下载素材 ID。
// 输出：有序的纯文本标签候选与同源详情 URL；不请求网络。
(root, page, id, staticDetail = false) => {
  const clean = (value) => typeof value === 'string' ? value.replace(/\s+/g, ' ').trim() : '';
  const list = (scope, selector, cap = 256) => [...scope.querySelectorAll(selector)].slice(0, cap);
  const locale = '(?:(?!(?:music|gifs|users)/)[a-z]{2,5}(?:-(?:[a-z]{2}|[a-z]{4}))?/)?';
  const kind = '(?:music|sound-effects|photos|videos|illustrations|vectors|images|gifs)';
  const detailPattern = new RegExp(`^/${locale}${kind}/[^/]+-([0-9]+)/?$`, 'i');
  const searchPattern = new RegExp(`^/${locale}(?:${kind}/)?search/[^/]+`, 'i');
  const categoryPattern = new RegExp(`^/${locale}${kind}/[^/]+/?$`, 'i');
  const base = new URL(page);
  const same = (node) => {
    try {
      const url = new URL(node.getAttribute('href'), base);
      return url.origin === base.origin && !url.username && !url.password ? url : null;
    } catch { return null; }
  };
  const linkId = (url) => url?.pathname.match(detailPattern)?.[1];
  const chrome = 'header, footer, nav, [role="navigation"], [role="banner"], [role="contentinfo"], '
    + '[rel~="next"], [rel~="prev"], [class*="pagination" i], [aria-label*="pagination" i]';
  const chips = '[rel~="tag"], [data-tag], [data-tags] a, [itemprop="keywords"], '
    + '[class*="tag-chip" i], [class*="keyword-chip" i]';
  const candidates = [];
  const seen = new Set();
  const add = (value) => {
    for (const part of clean(value).slice(0, 768).split(/[,;，；]/)) {
      const tag = part.trim();
      if (!tag || tag.length > 96 || candidates.length >= 64) continue;
      const key = tag.toLowerCase();
      if (!seen.has(key)) {
        seen.add(key);
        candidates.push(tag);
      }
    }
  };
  const collect = (scope, detail) => {
    for (const link of list(scope, 'a[href]', 512)) {
      if (link.closest(chrome)) continue;
      const url = same(link);
      if (url && !/\/page\/\d+\/?$/i.test(url.pathname) && !url.searchParams.has('page') &&
          (searchPattern.test(url.pathname) || (!staticDetail &&
          ['genre', 'mood', 'theme'].some((key) => url.searchParams.has(key))))) add(link.textContent);
    }
    if (!detail) {
      for (const chip of list(scope, chips, 128)) {
        if (!chip.closest(chrome)) add(clean(chip.textContent) || chip.getAttribute('data-tag'));
      }
    }
  };
  if (linkId(base) !== id) {
    if (staticDetail || linkId(base)) return { tags: [], tag_source_url: '' };
    const links = list(root, 'a[href]', 8192).filter((a) => linkId(same(a)) === id && !a.closest(chrome));
    let source = '';
    for (const link of links.slice(0, 16)) {
      const url = same(link);
      url.search = '';
      url.hash = '';
      source ||= url.href;
      let scope = null;
      for (let node = link.parentElement, depth = 0; node && depth < 8; node = node.parentElement, depth++) {
        if (node.matches('main, body, html, [role="main"]')) break;
        const anchors = node.querySelectorAll('a[href]');
        if (anchors.length > 512 || [...anchors].some((a) => {
          const other = linkId(same(a));
          return other && other !== id;
        })) break;
        scope = node;
        if (node.matches('article, li, tr, [role="listitem"], [data-item-id], [data-media-id], [class*="card" i]')) break;
      }
      if (scope) collect(scope, false);
    }
    return { tags: candidates, tag_source_url: source };
  }

  collect(root, true);
  const values = (value, depth = 0) => {
    if (depth > 4) return;
    if (typeof value === 'string') add(value);
    else if (Array.isArray(value)) value.slice(0, 24).forEach((item) => values(item, depth + 1));
    else if (value && typeof value === 'object') values(value.name ?? value['@value'], depth + 1);
  };
  const ld = (value, depth = 0) => {
    if (!value || typeof value !== 'object' || depth > 5) return;
    if (Array.isArray(value)) {
      value.slice(0, 24).forEach((item) => ld(item, depth + 1));
      return;
    }
    const types = [value['@type']].flat();
    if (!types.some((type) => /(?:ItemList|BreadcrumbList|WebSite)$/i.test(type))) {
      for (const key of ['genre', 'keywords', 'about']) values(value[key]);
    }
    for (const key of ['@graph', 'mainEntity']) ld(value[key], depth + 1);
  };
  for (const script of list(root, 'script[type="application/ld+json"]', 16)) {
    const raw = script.textContent;
    if (raw.length > 65536) continue;
    try { ld(JSON.parse(raw)); } catch { /* Ignore malformed blocks. */ }
  }
  if (!staticDetail) {
    add(root.querySelector('meta[name="keywords" i]')?.getAttribute('content'));
    for (const crumb of list(root, '[aria-label*="breadcrumb" i] a[href], [itemtype$="BreadcrumbList"] a[href], [data-breadcrumb] a[href]', 24)) {
      const url = same(crumb);
      if (url && (searchPattern.test(url.pathname) || (!linkId(url) && categoryPattern.test(url.pathname)))) {
        add(crumb.textContent);
      }
    }
  }
  return { tags: candidates, tag_source_url: '' };
}
