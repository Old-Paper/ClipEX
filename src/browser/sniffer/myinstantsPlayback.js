// 职责：在 document-start 观察 MyInstants 实际开始的试听。
// 输入：站点 play、原生 Audio 创建/播放、可信播放事件。
// 输出：去重后的当前页同源 MP3，不向网站新增任何试听动作。
function myinstantsPlayback({ mp3, played, route, generation, then }) {
  const AudioCtor = window.Audio;
  const proto = window.HTMLAudioElement?.prototype;
  if (!proto) return;
  const apply = Reflect.apply;
  const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
  const state = new WeakMap();
  const detached = new WeakSet();
  let siteSource = null;

  function request(audio) {
    route();
    const entry = { generation: generation(), raw: siteSource, sent: false, awaiting: true };
    state.set(audio, entry);
    return entry;
  }

  function report(audio, entry) {
    route();
    if (entry.sent || entry.generation !== generation()) return;
    const source = mp3(audio.currentSrc) || mp3(audio.src) || mp3(entry.raw);
    if (!source) return;
    entry.sent = true;
    played(source);
  }

  function onPlaying(event) {
    const audio = event.target;
    if (!event.isTrusted || !(audio instanceof window.HTMLAudioElement)) return;
    const entry = state.get(audio) || request(audio);
    if (!entry.awaiting && entry.sent) return;
    report(audio, entry);
    entry.awaiting = false;
  }

  function watch(audio) {
    if (detached.has(audio)) return;
    detached.add(audio);
    listen(audio, 'playing', onPlaying);
    listen(audio, 'pause', (event) => { if (event.isTrusted) state.delete(audio); });
    listen(audio, 'ended', (event) => { if (event.isTrusted) state.delete(audio); });
  }

  const original = proto.play;
  if (typeof original === 'function') {
    Object.defineProperty(proto, 'play', { configurable: true, writable: true, value: function (...args) {
      const result = apply(original, this, args);
      const entry = request(this);
      watch(this);
      try {
        then(result, () => report(this, entry), () => { entry.awaiting = false; });
      } catch { /* 仍由可信 playing 事件确认实际播放。 */ }
      return result;
    } });
  }

  if (typeof AudioCtor === 'function') {
    const wrap = (audio) => {
      watch(audio);
      return audio;
    };
    window.Audio = new Proxy(AudioCtor, {
      apply(target, receiver, args) { return wrap(apply(target, receiver, args)); },
      construct(target, args, newTarget) { return wrap(Reflect.construct(target, args, newTarget)); },
    });
  }

  listen(window, 'playing', onPlaying, true);
  for (const type of ['pause', 'ended']) {
    listen(window, type, (event) => { if (event.isTrusted) state.delete(event.target); }, true);
  }

  // 获取定义及后续赋值；仅把参数提供给同一次真实原生播放，不把调用等同于成功。
  const descriptor = Object.getOwnPropertyDescriptor(window, 'play');
  if (!descriptor || descriptor.configurable && Object.hasOwn(descriptor, 'value') && descriptor.writable) {
    let implementation = descriptor?.value;
    let wrapped;
    const set = (next) => {
      if (next === wrapped) return;
      implementation = next;
      wrapped = typeof next === 'function' ? new Proxy(next, {
        apply(target, receiver, args) {
          const before = siteSource;
          siteSource = mp3(args[0]);
          try { return apply(target, receiver, args); } finally { siteSource = before; }
        },
      }) : undefined;
    };
    set(implementation);
    Object.defineProperty(window, 'play', { configurable: true, enumerable: descriptor?.enumerable ?? true,
      get: () => wrapped || implementation, set });
  }
}
