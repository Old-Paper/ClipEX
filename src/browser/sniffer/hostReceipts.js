// 职责：按到达顺序验签宿主回执，不信任页面可观察的事件或对象。
// 输入：document-start 固定的控制器公钥及有界的签名字符串。
// 输出：仅向私有适配器交付通过 P-256 验签的新序号消息。
function hostReceipts(publicB64, accept) {
  const subtle = crypto.subtle;
  if (!subtle) return; // No insecure-context fallback to unsigned messages.
  const decode = window.atob.bind(window);
  const Bytes = Uint8Array;
  const char = Function.prototype.call.bind(String.prototype.charCodeAt);
  const slice = Function.prototype.call.bind(String.prototype.slice);
  const then = Function.prototype.call.bind(Promise.prototype.then);
  const parse = JSON.parse;
  const safeSeq = Number.isSafeInteger;
  const verify = subtle.verify.bind(subtle);
  const algorithm = { __proto__: null, name: 'ECDSA', hash: 'SHA-256' };
  function bytes(b64) {
    const raw = decode(b64), out = new Bytes(raw.length);
    for (let i = 0; i < raw.length; i++) out[i] = char(raw, i);
    return out;
  }
  const queue = makeWire();
  let head = 0, tail = 0, busy = false, key = null, last = 0;
  function next() {
    if (!key || busy || head === tail) return;
    const packet = queue[head];
    delete queue[head++];
    busy = true;
    function done() { busy = false; next(); }
    try {
      const body = slice(packet, 88);
      const sig = bytes(slice(packet, 0, 88)); // 64-byte P1363 (r||s), base64.
      then(verify(algorithm, key, sig, encodeWire(body)), (ok) => {
        try {
          if (ok !== true) return;
          const frame = parse(body);
          if (frame.channel !== 'clipex-host-receipt-v1' || !safeSeq(frame.seq) || frame.seq <= last) return;
          last = frame.seq;
          accept(frame.payload);
        } finally { done(); }
      }, done);
    } catch { done(); }
  }
  const imported = subtle.importKey('raw', bytes(publicB64), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']);
  then(imported, (value) => { key = value; next(); }, () => {});
  listenWire('message', (event) => {
    const packet = event.data;
    if (typeof packet !== 'string' || packet.length <= 88 || packet.length > 16384 || tail - head >= 32) return;
    queue[tail++] = packet;
    next();
  });
}
