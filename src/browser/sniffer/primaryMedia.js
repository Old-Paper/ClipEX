// 职责：维护同一文档内的限量候选与主素材选择。
// 输入：排序后的候选、Pin ID、当前详情音效或真实试听。
// 输出：限量增量观测与明确的主项（歧义时 null）。
function primaryMedia(keyFor, changed) {
  const keep = new Map();
  const dirty = new Set();
  let played = null;
  let detail = null;
  const get = (key) => keep.get(key)?.item;

  function accept({ key, kind, name, label, variants, preview, pin_id, media_hash, role }, standalone = false) {
    const prior = keep.get(key);
    const overflow = !prior && keep.size >= 200;
    if (overflow && !standalone) return null;
    const scores = new Map(prior?.scores);
    for (const { url, score } of variants) {
      const value = scores.get(url);
      if (value === undefined || value < score) scores.set(url, score);
    }
    const ordered = [...scores].sort((a, b) => b[1] - a[1]);
    const ranked = ordered.slice(0, 6);
    if (!ranked.length) return null;
    if (key.startsWith('pin-video:') && ranked.length === 6) {
      const hls = ordered.find(([url]) => /\.m3u8(?:\?|$)/i.test(url));
      if (hls && !ranked.includes(hls)) ranked[5] = hls;
    }
    const candidates = ranked.map(([url]) => url);
    if (key.startsWith('pin-')) name = candidates[0].split('?', 1)[0].split('/').at(-1);
    const old = prior?.item;
    const item = { key, name, kind, label, candidates };
    if (preview || old?.preview) item.preview = preview || old.preview;
    if (pin_id || old?.pin_id) item.pin_id = pin_id || old.pin_id;
    if (media_hash || old?.media_hash) item.media_hash = media_hash || old.media_hash;
    if (role) item.role = role;
    const isPlayed = role === 'played';
    if (overflow && isPlayed) {
      // Native prioritizes actual playback even when its bucket is full.
      const oldest = keep.keys().next().value;
      keep.delete(oldest);
      dirty.delete(oldest);
    } else if (overflow) return item;
    if (!old || name !== old.name || label !== old.label || item.preview !== old.preview ||
        item.pin_id !== old.pin_id || item.media_hash !== old.media_hash || isPlayed ||
        old.candidates.length !== candidates.length || candidates.some((url, i) => url !== old.candidates[i])) {
      keep.set(key, { item, scores: new Map(ranked) });
      if (isPlayed) {
        played = key;
        dirty.delete(key);
        keep.delete(key);
        keep.set(key, { item, scores: new Map(ranked) });
      }
      dirty.add(key);
      changed();
    } else prior.scores = new Map(ranked);
    return get(key);
  }

  function route() {
    keep.clear();
    dirty.clear();
    played = detail = null;
  }

  function drain(limit) {
    const items = [];
    for (const key of dirty) {
      dirty.delete(key);
      const item = get(key);
      items.push(item);
      if (item.role === 'played') {
        const { role: _, ...observed } = item;
        keep.get(key).item = observed;
      }
      if (items.length >= limit) break;
    }
    return items;
  }

  function audioDetail(item) {
    const next = item && get(item.key) ? item.key : null;
    if (next !== detail) { detail = next; changed(); }
  }

  return { accept, get, route, drain, audioDetail, audio: () => get(detail) || get(played), dirty, keyFor };
}
