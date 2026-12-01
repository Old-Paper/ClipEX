// 职责：提取和合并 Pinterest 原图、视频及预览候选。
// 输入：受限 JSON 状态、pinimg 请求 URL 与图片 DOM 属性。
// 输出：以媒体哈希去重、按质量降序的候选；不改写页面。
function pinterestParser(asUrl, emit) {
  const imageExt = /\.(?:jpe?g|png|webp|gif|avif)$/i;
  const videoExt = /\.(?:mp4|m3u8)$/i;
  const imagePath = /^\/(originals|\d{2,4}x\d{0,4}(?:_[a-z]+)?)\/([a-f\d]{2}\/[a-f\d]{2}\/[a-f\d]{2}\/([a-f\d]{16,64})\.[a-z]+)$/i;
  const standardSizes = ['736x', '564x', '474x', '236x'];
  const scripts = new WeakMap();

  function cdn(raw) {
    const url = asUrl(raw);
    return url?.protocol === 'https:' && !url.port && /(?:^|\.)pinimg\.com$/.test(url.hostname) ? url : null;
  }

  function image(raw, priority = 0) {
    const url = cdn(raw);
    const parts = url && imagePath.exec(url.pathname);
    if (!parts || !imageExt.test(parts[2])) return null;
    const width = parseInt(parts[1], 10);
    if (width && (width < 200 || /_(?:rs|avatar|icon)$/i.test(parts[1]))) return null;
    return { url, parts, width, priority };
  }

  function images(sources) {
    const groups = new Map();
    for (const { raw, priority } of sources) {
      const item = image(raw, priority);
      if (!item) continue;
      const key = `pin-image:${item.parts[3].toLowerCase()}`;
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(item);
    }
    for (const [key, group] of groups) {
      group.sort((a, b) => b.priority - a.priority || (b.width || 9999) - (a.width || 9999));
      const [first] = group;
      const ext = first.parts[2].split('.').at(-1);
      let variants = group.map(({ url, width, priority }) => ({
        url: url.href, score: width ? width + priority : 10000 + priority,
      }));
      const sizes = first.width ? ['originals', ...standardSizes] : standardSizes;
      variants = variants.concat(sizes.map((size) => ({
        url: `${first.url.origin}/${size}/${first.parts[2]}`,
        score: size === 'originals' ? 9000 : parseInt(size, 10) - 1,
      })));
      const preview = group.filter(({ width }) => width).at(-1)?.url.href;
      emit({ key, kind: 'image', name: `${first.parts[3]}.${ext}`, label: '原图', variants, preview });
    }
  }

  function videos(sources) {
    const variants = [];
    for (const { raw, width = 0, height = 0 } of sources) {
      const url = cdn(raw);
      if (!url || !videoExt.test(url.pathname)) continue;
      const score = Math.min(8192, Math.max(Number(width) || 0, Number(height) || 0));
      variants.push({ url, score: score + (/\.m3u8$/i.test(url.pathname) ? 1 : 10000) });
    }
    if (!variants.length) return;
    const path = variants[0].url.pathname;
    const match = /\/([a-f\d]{16,64})(?:[._/-]|$)/i.exec(path);
    const stem = (match?.[1] || path.split('/').at(-1).replace(/\.(mp4|m3u8)$/i, '')).toLowerCase();
    emit({
      key: `pin-video:${stem.slice(0, 100)}`, kind: 'video', name: `${stem.slice(0, 100)}.mp4`,
      label: '视频', variants: variants.map(({ url, score }) => ({ url: url.href, score })),
    });
  }

  function network(raw) {
    const url = cdn(raw);
    if (!url) return false;
    if (imageExt.test(url.pathname)) {
      images([{ raw: url.href }]);
    } else if (videoExt.test(url.pathname)) {
      videos([{ raw: url.href }]);
    }
    return true;
  }

  function dom(node) {
    const attr = (name) => node.getAttribute(name);
    if (node.tagName === 'IMG' || node.tagName === 'SOURCE' && (attr('srcset') || attr('data-srcset'))) {
      if (node.closest('[data-test-id*="avatar" i], [data-test-id*="icon" i]')) return true;
      if (/avatar|profile picture|头像/i.test(attr('alt') || '')) return true;
      const dimensions = [node.naturalWidth, node.naturalHeight, Number(attr('width')), Number(attr('height'))];
      if (dimensions.some((value) => value > 0 && value < 120)) return true;
      const raws = [node.currentSrc, attr('src'), attr('data-src')];
      const set = attr('srcset') || attr('data-srcset');
      if (set?.length <= 16000) {
        for (const part of set.split(',').slice(0, 24)) raws.push(part.trim().split(/\s+/, 1)[0]);
      }
      images(raws.map((raw) => ({ raw })));
      return raws.some((raw) => cdn(raw));
    } else if (node.tagName === 'VIDEO' || node.tagName === 'SOURCE' || node.tagName === 'A') {
      network(node.currentSrc);
      network(attr(node.tagName === 'A' ? 'href' : 'src'));
    }
  }

  function inspect(root) {
    const stack = [[root, 0]];
    let remaining = 14000;
    while (stack.length && remaining-- > 0) {
      const [value, depth] = stack.pop();
      if (!value || typeof value !== 'object' || depth > 22) continue;
      const imageMap = value.images;
      if (imageMap && typeof imageMap === 'object') {
        const orig = imageMap.orig || imageMap.originals;
        const sources = orig?.url ? [{ raw: orig.url, priority: 1000 }] : [];
        for (const [size, item] of Object.entries(imageMap).slice(0, 24)) {
          if (item?.url && size !== 'orig' && size !== 'originals') sources.push({ raw: item.url });
        }
        images(sources);
      }
      const list = value.video_list || value.videoList;
      if (list && typeof list === 'object') {
        videos(Object.entries(list).slice(0, 30).map(([id, item]) => ({
          raw: item?.url, width: item?.width, height: item?.height || parseInt(id.replace(/^\D+/, ''), 10),
        })));
      }
      for (const child of Object.values(value)) {
        if (child && typeof child === 'object' && stack.length < 3000) stack.push([child, depth + 1]);
      }
    }
  }

  const parse = JSON.parse;
  function json(text, allowAssignment = false) {
    if (typeof text !== 'string' || !text || text.length > 2_500_000) return;
    let source = text.trim();
    if (allowAssignment) {
      source = source.replace(/^(?:window\.)?__(?:PWS_DATA|INITIAL_STATE|NEXT_DATA)__\s*=\s*/, '').replace(/;\s*$/, '');
    }
    if (source[0] !== '{' && source[0] !== '[') return;
    try { inspect(parse(source)); } catch { /* 不执行内联脚本。 */ }
  }

  function script(node) {
    const type = node.getAttribute('type');
    const id = node.id || '';
    const state = /(?:PWS_DATA|INITIAL_STATE|NEXT_DATA|RELAY_STORE)/i.test(id);
    if (type !== 'application/json' && !state && (type || node.hasAttribute('src'))) return;
    const text = node.textContent;
    if (scripts.get(node) === text) return;
    if (text?.length <= 2_500_000) scripts.set(node, text);
    if (type === 'application/json' || state || /^\s*(?:window\.)?__(?:PWS_DATA|INITIAL_STATE|NEXT_DATA)__\s*=/.test(text)) {
      json(text, type !== 'application/json');
    }
  }

  async function responseJson(response, onText) {
    // Content-Length 可以缺失或指压缩字节数，因此独立限制解压后的正文。
    if (Number(response.headers.get('content-length')) > 2_500_000) return;
    const reader = response.clone().body?.getReader();
    if (!reader) return;
    const decoder = new TextDecoder();
    let size = 0;
    let text = '';
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > 2_500_000) {
        reader.cancel().catch(() => {});
        return;
      }
      text += decoder.decode(value, { stream: true });
    }
    onText(text + decoder.decode());
  }

  return { network, dom, json, script, responseJson, inspect };
}
