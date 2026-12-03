// 职责：限定同一 Pinterest 媒体的候选链和 Pin 身份映射。
// 输入：已验证的 HTTPS CDN URL、声明的 Pin ID 和质量。
// 输出：稳定短键、质量顺序和随页面释放的有界媒体索引。
function pinMediaMap(emit, keyFor) {
  const pins = new Map();
  const media = new Map();
  const hashes = new Map();
  const pinId = (id) => typeof id === 'string' && /^[0-9]{1,32}$/.test(id) ? id : undefined;

  function observe({ kind, hash, pin, identity, ...item }, standalone = false) {
    const key = `pin-${kind}:${keyFor(identity)}`;
    const overflow = !media.has(key) && media.size >= 200;
    if (overflow && !standalone) return null;
    const result = emit({ ...item, key, kind, pin_id: pinId(pin), media_hash: hash }, standalone);
    if (result && !overflow) {
      media.set(key, result);
      if (hash) {
        const hashKey = `${kind}:${hash}`;
        if (!hashes.has(hashKey)) hashes.set(hashKey, key);
        else if (hashes.get(hashKey) !== key) hashes.set(hashKey, null);
      }
      if (pinId(pin)) {
        if (!pins.has(pin) && pins.size < 200) pins.set(pin, new Set());
        const keys = pins.get(pin);
        if (keys && keys.size < 16) keys.add(key);
      }
    }
    return result;
  }

  function primary(pin) {
    const known = [...(pins.get(pin) || [])].map((key) => media.get(key));
    const videos = known.filter((item) => item.kind === 'video');
    if (videos.length) return videos.length === 1 ? videos[0] : null;
    return known.length === 1 ? known[0] : null;
  }

  function reset() {
    pins.clear();
    media.clear();
    hashes.clear();
  }

  function byHash(kind, hash, pin) {
    const key = hashes.get(`${kind}:${hash}`);
    const item = media.get(key);
    return !pin || !item?.pin_id || pins.get(pin)?.has(key) ? item : null;
  }

  return { observe, primary, reset, pinId, byHash,
    hasImage: (pin, hash) => pins.get(pin)?.has(hashes.get(`image:${hash}`)) === true,
  };
}
