// 职责：连接专用 WebView2 CDP 页面并提供可信输入、页面求值和故障收集。
// 输入：隔离入口已验证归属的 CDP 端口及可选启动观察函数。
// 输出：有时限的 UI 操作和逐类诊断，拒绝非本地或非 ClipEX 目标。
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

export async function until(description, probe, timeout = 15_000) {
  const deadline = Date.now() + timeout;
  do {
    const value = await probe();
    if (value) return value;
    await sleep(100);
  } while (Date.now() < deadline);
  throw new Error(`Timed out: ${description}`);
}

const appOrigin = /^(?:https?:\/\/tauri\.localhost|tauri:\/\/localhost)(?:\/|$)/;
const csp = /content security policy|blocked[-_ ]?by[-_ ]?csp|violat\w*[^\n]*\bCSP\b/i;
const redact = (value) => String(value).replace(/https?:\/\/127\.0\.0\.1:\d+\/[^\s"'<>),]*/gi, '<isolated-loopback-url>');

export async function connect(port, preload) {
  const endpoint = await until('isolated ClipEX page target', async () => {
    const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(2000) });
    assert(response.ok, 'CDP target discovery failed');
    const pages = (await response.json()).filter((target) => target.type === 'page' && appOrigin.test(target.url));
    assert(pages.length < 2, 'Expected only one ClipEX page in the isolated browser');
    return pages[0]?.webSocketDebuggerUrl;
  });
  const url = new URL(endpoint);
  assert(url.protocol === 'ws:' && url.hostname === '127.0.0.1' && url.port === port, 'Unexpected CDP endpoint');
  const ws = new WebSocket(url);
  const diagnostics = { unhandled: new Set(), csp: new Set(), warnings: new Set(), errors: new Set() };
  const pending = new Map();
  let next = 0;
  function onEvent({ method, params }) {
    if (method === 'Runtime.exceptionThrown') {
      const detail = params.exceptionDetails;
      diagnostics.unhandled.add(redact(detail.exception?.description ?? detail.text));
    } else if (method === 'Network.loadingFailed' && /csp/i.test(params.blockedReason ?? '')) {
      diagnostics.csp.add('Network blocked by CSP');
    } else if (method === 'Log.entryAdded' || method === 'Runtime.consoleAPICalled') {
      const level = params.entry?.level ?? params.type;
      const text = redact(params.entry?.text ?? params.args.map((arg) => arg.value ?? arg.description ?? '').join(' '));
      if (csp.test(text)) diagnostics.csp.add(text);
      if (text.startsWith('Unhandled rejection:')) diagnostics.unhandled.add(text);
      if (level === 'warning') diagnostics.warnings.add(text);
      if (level === 'error') diagnostics.errors.add(text);
    }
  }
  ws.addEventListener('message', ({ data }) => {
    const response = JSON.parse(data);
    if (response.id === undefined) onEvent(response);
    else {
      const reply = pending.get(response.id);
      if (response.error) reply?.reject(new Error(redact(response.error.message)));
      else reply?.resolve(response.result);
    }
  });
  ws.addEventListener('close', () => {
    for (const { reject } of pending.values()) reject(new Error('Isolated CDP connection closed'));
  });
  try {
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('CDP WebSocket connection timeout')), 5000);
      ws.addEventListener('open', () => { clearTimeout(timer); resolve(); }, { once: true });
      ws.addEventListener('error', () => { clearTimeout(timer); reject(new Error('CDP WebSocket connection failed')); }, { once: true });
    });
  } catch (error) {
    ws.close();
    throw error;
  }
  function send(method, params = {}, timeout = 10_000) {
    return new Promise((resolve, reject) => {
      const id = ++next;
      const finish = (callback) => (value) => {
        clearTimeout(timer);
        pending.delete(id);
        callback(value);
      };
      const fail = finish(reject);
      const timer = setTimeout(() => fail(new Error(`CDP command timed out: ${method}`)), timeout);
      pending.set(id, { resolve: finish(resolve), reject: fail });
      try { ws.send(JSON.stringify({ id, method, params })); }
      catch (error) { fail(error); }
    });
  }
  async function evaluate(fn, ...args) {
    const expression = `(${fn.toString()})(${args.map((arg) => JSON.stringify(arg)).join(',')})`;
    const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, 120_000);
    if (result.exceptionDetails) {
      const detail = result.exceptionDetails;
      throw new Error(redact(detail.exception?.description ?? detail.text));
    }
    return result.result.value;
  }
  async function reload() {
    await evaluate(() => { window.__step12aOldDocument = true; });
    await send('Page.reload', { ignoreCache: true });
    await until('ClipEX reloaded', async () => {
      try { return await evaluate(() => !window.__step12aOldDocument && Boolean(window.__TAURI_INTERNALS__?.invoke)); }
      catch (error) {
        if (/context|navigat/i.test(error.message)) return false;
        throw error;
      }
    });
  }
  const mouse = (point, type, extra = {}) => send('Input.dispatchMouseEvent', { ...point, type, ...extra });
  const move = (point) => mouse(point, 'mouseMoved');
  async function click(point, times = 1) {
    await move(point);
    for (let count = 1; count <= times; count++) {
      const params = { button: 'left', clickCount: count };
      await mouse(point, 'mousePressed', { ...params, buttons: 1 });
      await mouse(point, 'mouseReleased', { ...params, buttons: 0 });
    }
  }
  async function key(key, code, virtualCode) {
    const detail = { key, code, windowsVirtualKeyCode: virtualCode, nativeVirtualKeyCode: virtualCode };
    await send('Input.dispatchKeyEvent', { ...detail, type: 'rawKeyDown' });
    await send('Input.dispatchKeyEvent', { ...detail, type: 'keyUp' });
  }
  try {
    for (const domain of ['Page', 'Runtime', 'Log', 'Network']) await send(`${domain}.enable`);
    await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `
      addEventListener('securitypolicyviolation', (event) =>
        console.error('Content Security Policy violation: ' + event.effectiveDirective));
      addEventListener('unhandledrejection', (event) => console.error('Unhandled rejection: ' + String(event.reason)));
      (${preload.toString()})();
    ` });
    return { send, evaluate, reload, move, click, key, mouse, diagnostics, close: () => ws.close() };
  } catch (error) {
    ws.close();
    throw error;
  }
}

export function center(selector, scroll = false) {
  const el = document.querySelector(selector);
  if (!el) return null;
  if (scroll) el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const rect = el.getBoundingClientRect();
  const x = Math.floor((rect.left + rect.right) / 2);
  const y = Math.floor((rect.top + rect.bottom) / 2);
  return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
}

export function card(file, mode) {
  const candidate = [...document.querySelectorAll('[data-asset-id]')].find((el) =>
    [...el.querySelectorAll('[title]')].some((item) => item.title === file));
  if (!candidate) return null;
  if (mode === 'present') return true;
  const target = candidate.querySelector('[data-thumb]') ?? candidate;
  candidate.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  const rect = target.getBoundingClientRect();
  const x = Math.floor((rect.left + rect.right) / 2);
  const y = Math.floor((rect.top + rect.bottom) / 2);
  return candidate.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
}
