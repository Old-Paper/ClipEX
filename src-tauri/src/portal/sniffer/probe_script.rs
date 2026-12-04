// 职责：按依赖顺序装配唯一的顶帧 document-start 探针与原生回执接线。
// 输入：每个子视图的标签 ID、令牌和两站页面观察脚本。
// 输出：只使用 WebView2 原生消息的 v2 观察、主素材与快速保存桥。
pub(in crate::portal) fn script(tab: &str, token: &str, public: &str) -> String {
    let tab = serde_json::to_string(tab).expect("string serialization");
    let token = serde_json::to_string(token).expect("string serialization");
    let public = serde_json::to_string(public).expect("string serialization");
    let modules = concat!(
        include_str!("../../../../src/browser/sniffer/hostReceipts.js"), "\n",
        include_str!("../../../../src/browser/sniffer/primaryMedia.js"), "\n",
        include_str!("../../../../src/browser/sniffer/snifferNetwork.js"), "\n",
        include_str!("../../../../src/browser/sniffer/pinMediaMap.js"), "\n",
        include_str!("../../../../src/browser/sniffer/pinterestParser.js"), "\n",
        include_str!("../../../../src/browser/sniffer/quickFeedback.js"), "\n",
        include_str!("../../../../src/browser/sniffer/myinstantsPlayback.js"), "\n",
        include_str!("../../../../src/browser/sniffer/myinstantsAdapter.js"), "\n",
        include_str!("../../../../src/browser/sniffer/pinReceipts.js"), "\n",
        include_str!("../../../../src/browser/sniffer/pinterestQuick.js"), "\n",
        include_str!("../../../../src/browser/sniffer/snifferScript.js"), "\n",
    );
    format!("(() => {{ 'use strict';\nconst tab = {tab}, token = {token}, receiptPublic = {public};\n{WIRE}\n{modules}\n{INSTALL}\n}})();")
}

const WIRE: &str = r#"
if (self !== top || !['https:', 'http:'].includes(location.protocol) || !window.chrome?.webview?.postMessage) return;
const encoder = new TextEncoder();
const encodeWire = encoder.encode.bind(encoder);
const channel = window.chrome.webview;
const postWire = channel.postMessage.bind(channel);
const listenWire = channel.addEventListener.bind(channel);
const makeWire = Object.create.bind(Object, null);
const assignWire = Object.assign;
const stripWire = Object.setPrototypeOf;
const stringifyWire = JSON.stringify;
const BridgeURL = URL;
const wireDoc = crypto.randomUUID?.() || Array.from(crypto.getRandomValues(new Uint32Array(4))).join('-');
const routeWire = (raw) => { try { const u = new BridgeURL(raw); u.hash = ''; return u.href; } catch { return ''; } };
let wirePage = routeWire(location.href), wireNonce = '', wireEpoch = '', wireQuick = false;
function itemWire(item) {
  const candidates = stripWire([], null);
  for (let i = 0; i < 6 && i < item.candidates.length; i++) candidates[i] = item.candidates[i];
  return assignWire(makeWire(), {key:item.key, kind:item.kind, name:item.name, label:item.label,
    candidates, preview:item.preview, pin_id:item.pin_id, media_hash:item.media_hash, role:item.role});
}
function sendWire(kind, extra) {
  if (!wireNonce || wirePage !== routeWire(location.href) || (kind !== 'hello' && !wireEpoch)) return false;
  const value = assignWire(makeWire(), {v:2, tab_id:tab, doc_id:wireDoc, page:location.href, nav_nonce:wireNonce, kind}, extra);
  if (kind !== 'hello') value.epoch = wireEpoch;
  try {
    const text = token + '\n' + stringifyWire(value);
    if (encodeWire(text).length > 196608) return false;
    postWire(text);
    return true;
  } catch { return false; }
}
"#;

const INSTALL: &str = r#"
const adapterWire = installSniffer({
  observe(items) {
    const clean = [];
    for (let i = 0; i < items.length && i < 6; i++) clean[i] = itemWire(items[i]);
    sendWire('media', {items:stripWire(clean, null)});
  },
  primary(key) { sendWire('primary', {primary_key:key ?? null}); },
  status(id) { return wireQuick && sendWire('status', {request_id:id}); },
  quick(id, item) {
    if (!wireQuick) return false;
    const clean = itemWire(item);
    return sendWire('quick', {request_id:id, url:clean.candidates[0], title:clean.name, items:stripWire([clean], null)});
  },
});
hostReceipts(receiptPublic, (data) => {
  if (data?.v !== 2 || data.tab_id !== tab) return;
  const page = routeWire(location.href);
  if (data.kind === 'challenge' && typeof data.nav_nonce === 'string' && routeWire(data.page) === page) {
    if (wirePage === page && wireNonce && wireNonce !== data.nav_nonce) adapterWire.reset();
    wirePage = page;
    wireNonce = data.nav_nonce;
    wireEpoch = '';
    wireQuick = false;
    sendWire('hello');
  } else if (data.kind === 'ready' && wirePage === page && data.doc_id === wireDoc && wireNonce && data.nav_nonce === wireNonce && typeof data.epoch === 'string') {
    wireEpoch = data.epoch;
    wireQuick = data.quick_enabled === true;
    adapterWire.ready(wireQuick);
  } else if (data.kind === 'rehandshake' && wirePage === page && data.epoch === wireEpoch) {
    adapterWire.reset();
    wireEpoch = '';
    wireQuick = false;
    sendWire('hello');
  } else if (data.kind === 'job' && wirePage === page && wireEpoch && data.status?.tab_id === tab && data.status.epoch === wireEpoch) {
    adapterWire.feedback(data.status);
  }
});"#;
