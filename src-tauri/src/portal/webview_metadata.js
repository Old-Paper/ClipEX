// 职责：只读提取有界的页面作者、标签与媒体语义。
// 输入：当前下载页的原生 DOM 快照。
// 输出：与来源 URL 关联的结构化元数据；不发送网络请求。
(() => {
  const clip = (value, limit) => typeof value === 'string' ? value.slice(0, limit) : '';
  const meta = (key) => document.querySelector('meta[' + key + ']')?.content || '';
  const text = (el) => el?.getAttribute('content') || el?.getAttribute('data-author-name') ||
    el?.getAttribute('data-author') || el?.textContent || '';
  const samePath = (value) => {
    try {
      const url = new URL(value, location.href);
      return url.origin === location.origin ? url.pathname : '';
    } catch { return ''; }
  };
  const authorLink = [...document.querySelectorAll('main a[href*="/users/"], article a[href*="/users/"]')]
    .slice(0, 16).find((el) => /^\/(?:[a-z]{2}(?:-[a-z]{2})?\/)?users\/[^/]+\/?$/i.test(samePath(el.href)) && text(el).trim());
  const author = authorLink && /(?:^|\.)pixabay\.com$/i.test(location.hostname) ? text(authorLink) :
    meta('name="author"') || meta('property="article:author"') ||
    text(document.querySelector('[rel~="author"], [itemprop="author"] [itemprop="name"], [itemprop="author"], [data-author-name], [data-author]')) || text(authorLink);
  const license = document.querySelector('a[rel~="license"], link[rel~="license"], a[itemprop="license"]');
  const tags = new Map();
  const addTag = (value) => {
    const tag = clip(value, 80).trim();
    if (tag && tags.size < 8 && !tags.has(tag.toLowerCase())) tags.set(tag.toLowerCase(), tag);
  };
  const elements = document.querySelectorAll('a[rel~="tag"], [data-tags] a, [data-tag], [itemprop="keywords"], meta[property="article:tag"]');
  for (let i = 0; i < Math.min(elements.length, 32); i++) {
    const el = elements[i];
    const value = el.getAttribute('data-tag') || text(el);
    for (const tag of value.slice(0, 640).split(',')) addTag(tag);
  }
  for (const tag of meta('name="keywords"').slice(0, 1024).split(',')) addTag(tag);
  const canonical = document.querySelector('link[rel="canonical"]')?.href;
  const breadcrumb = document.querySelectorAll('nav[aria-label*="breadcrumb" i] a, [itemtype$="BreadcrumbList"] a, [data-breadcrumb] a');
  const contexts = [canonical && samePath(canonical), meta('property="og:type"'),
    meta('property="article:section"'), document.querySelector('main[data-content-kind]')?.dataset.contentKind];
  for (let i = 0; i < Math.min(breadcrumb.length, 16); i++) {
    contexts.push(samePath(breadcrumb[i].href), clip(text(breadcrumb[i]), 80));
  }
  const classify = (value) => {
    const words = clip(value, 320).toLowerCase().split(/[/:._\s]+/);
    if (words.some((word) => ['sfx', 'sound-effects', 'free-sound-effects', '音效'].includes(word)) || /\bsound effects?\b/i.test(value)) return 'sfx';
    if (words.some((word) => ['music', 'free-stock-music', '音乐'].includes(word))) return 'music';
    if (words.some((word) => ['video', 'videos', 'free-stock-video', '视频'].includes(word))) return 'video';
    if (words.some((word) => ['photo', 'photos', 'image', 'images', 'illustrations', 'vectors', '图片'].includes(word))) return 'image';
    return '';
  };
  return { url: clip(location.href, 16384), title: clip(document.title, 240),
    og_title: clip(meta('property="og:title"'), 240), author: clip(author.trim(), 256),
    license_url: clip(license?.href, 2048), tags: [...tags.values()],
    content_hint: contexts.map(classify).find(Boolean) || '' };
})()
