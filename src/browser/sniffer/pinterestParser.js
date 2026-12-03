// 职责：解析 Pinterest 的首屏、网络及 DOM，拒绝非媒体和小型装饰。
// 输入：当前页面的受限 JSON、HTTPS pinimg URL 和媒体 DOM 属性。
// 输出：仅同一资源的去重候选，声明原图和高清视频优先。
function pinterestParser(asUrl, emit, keyFor) {
  const maxJson = 2_500_000;
  const imagePath = /^\/(originals|\d{2,4}x\d{0,4})\/([a-f\d]{2}\/[a-f\d]{2}\/[a-f\d]{2}\/([a-f\d]{16,64})\.(?:jpe?g|png|webp|gif|avif))$/i;
  const videoHash = /(?:^|[\/._-])([a-f\d]{16,64})(?=$|[\/._-])/i;
  const decoration = /avatar|profile[-_ ]?(?:picture|image)|placeholder|favicon|icon|头像/i;
  const map = pinMediaMap(emit, keyFor);
  const scripts = new WeakMap();

  function cdn(raw) {
    const url = asUrl(raw);
    return url?.protocol === 'https:' && !url.port && /^(?:[a-z\d-]+\.)*pinimg\.com$/.test(url.hostname) &&
      !/%(?:0[0-9a-f]|1[0-9a-f]|7f|2e|25|2f|5c)/i.test(url.pathname) ? url : null;
  }

  function pictures(sources, pin, standalone = false) {
    let result = null;
    for (const { raw, declared = false } of sources) {
      const url = cdn(raw);
      const match = url && imagePath.exec(url.pathname);
      if (!match) continue;
      const [, size, path, hash] = match;
      const [width, height] = size.split('x');
      if (size !== 'originals' && (Number(width) < 200 || height && Number(height) < 200)) continue;
      const isOriginal = size === 'originals';
      const variants = [{ url: url.href, score: isOriginal ? 12000 + Number(declared) : Number(width) }];
      if (!isOriginal) {
        variants.push({ url: `${url.origin}/originals/${path}${url.search}`, score: 11000 });
        variants.push({ url: `${url.origin}/736x/${path}${url.search}`, score: 735 });
      }
      result = map.observe({ kind: 'image', pin, hash: hash.toLowerCase(), identity: path.toLowerCase(),
        name: path.split('/').at(-1), label: '原图', variants, preview: isOriginal ? undefined : url.href }, standalone) || result;
    }
    return result;
  }

  function videos(sources, pin) {
    for (const { raw, width = 0, height = 0 } of sources) {
      const url = cdn(raw);
      const ext = url && /\.(mp4|m3u8)$/i.exec(url.pathname)?.[1].toLowerCase();
      if (!ext) continue;
      const hash = videoHash.exec(url.pathname)?.[1].toLowerCase();
      const quality = Math.min(8192, Math.max(Number(width) || 0, Number(height) || 0));
      map.observe({ kind: 'video', pin, hash, identity: hash || url.href,
        name: url.pathname.split('/').at(-1), label: '视频',
        variants: [{ url: url.href, score: quality + (ext === 'mp4' ? 10000 : 1) }] });
    }
  }

  function network(raw) {
    const url = asUrl(raw);
    if (!url || !/(?:^|\.)pinimg\.com$/.test(url.hostname)) return;
    pictures([{ raw: url.href }]);
    videos([{ raw: url.href }]);
  }

  function dom(node) {
    const attr = (name) => node.getAttribute(name);
    if (node.tagName === 'IMG' || node.tagName === 'SOURCE' && (attr('srcset') || attr('data-srcset'))) {
      if (node.closest('[data-test-id*="avatar" i], [data-test-id*="icon" i]') || decoration.test(attr('alt') || '')) return;
      const dimensions = [node.naturalWidth, node.naturalHeight, Number(attr('width')), Number(attr('height'))];
      if (dimensions.some((n) => n > 0 && n < 120)) return;
      const raws = [node.currentSrc, attr('src'), attr('data-src')];
      const set = attr('srcset') || attr('data-srcset');
      if (set?.length <= 16000) {
        for (const part of set.split(',').slice(0, 24)) raws.push(part.trim().split(/\s+/, 1)[0]);
      }
      pictures(raws.map((raw) => ({ raw })));
    } else if (['VIDEO', 'SOURCE', 'A'].includes(node.tagName)) {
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
      const pin = map.pinId(value.pin_id ?? value.pinId ?? value.id);
      const imageMap = value.images;
      if (imageMap && typeof imageMap === 'object') {
        const orig = imageMap.orig || imageMap.originals;
        const sources = orig?.url ? [{ raw: orig.url, declared: true }] : [];
        for (const [size, item] of Object.entries(imageMap).slice(0, 24)) {
          if (item?.url && !['orig', 'originals'].includes(size)) sources.push({ raw: item.url });
        }
        pictures(sources, pin);
      }
      const container = value.videos;
      const list = value.video_list || value.videoList || container?.video_list || container?.videoList;
      if (list && typeof list === 'object') {
        videos(Object.entries(list).slice(0, 30).map(([id, item]) => ({
          raw: item?.url, width: item?.width, height: item?.height || Number(id.match(/\d+/)?.[0]),
        })), pin);
      }
      for (const key in value) {
        if (!Object.hasOwn(value, key) || decoration.test(key) || stack.length >= 3000) continue;
        if (key === 'videos' && list) continue;
        const child = value[key];
        if (child && typeof child === 'object') stack.push([child, depth + 1]);
      }
    }
  }

  const parse = JSON.parse;
  function json(text, allowAssignment = false) {
    if (typeof text !== 'string' || !text || text.length > maxJson) return;
    let source = text.trim();
    if (allowAssignment) {
      source = source.replace(/^(?:window\.)?__(?:PWS_DATA|INITIAL_STATE|NEXT_DATA)__\s*=\s*/, '').replace(/;\s*$/, '');
    }
    if (source[0] !== '{' && source[0] !== '[') return;
    try { inspect(parse(source)); } catch { /* 不执行内联脚本。 */ }
  }

  function script(node) {
    const type = node.getAttribute('type');
    const state = /(?:PWS_DATA|INITIAL_STATE|NEXT_DATA|RELAY_STORE)/i.test(node.id || '');
    const text = node.textContent;
    if (typeof text !== 'string' || text.length > maxJson || scripts.get(node) === text) return;
    if (type === 'application/json' || state || !type && !node.hasAttribute('src') &&
        /^\s*(?:window\.)?__(?:PWS_DATA|INITIAL_STATE|NEXT_DATA)__\s*=/.test(text)) {
      scripts.set(node, text);
      json(text, type !== 'application/json');
    }
  }

  async function responseJson(response, onText) {
    if (Number(response.headers.get('content-length')) > maxJson) return;
    const reader = response.clone().body?.getReader();
    if (!reader) return;
    const decoder = new TextDecoder();
    let size = 0;
    let text = '';
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > maxJson) {
        reader.cancel().catch(() => {});
        return;
      }
      text += decoder.decode(value, { stream: true });
    }
    onText(text + decoder.decode());
  }

  function identity(raw, kind) {
    const url = cdn(raw);
    if (!url) return null;
    if (kind === 'image') return imagePath.exec(url.pathname)?.[3]?.toLowerCase() || null;
    return /\.(?:mp4|m3u8)$/i.test(url.pathname) ? videoHash.exec(url.pathname)?.[1]?.toLowerCase() || null : null;
  }

  return { network, dom, json, script, responseJson, inspect, identity,
    image: (raw) => pictures([{ raw }], undefined, true), primary: map.primary, byHash: map.byHash,
    hasImage: map.hasImage, reset: map.reset };
}
