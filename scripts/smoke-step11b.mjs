// 职责：通过独占的 WebView2 CDP 端口核验 STEP 11-B 静帧卡片、快速预览及错误回退。
// 输入：隔离 Release 的 CDP 端口与临时素材库路径。
// 输出：实际显示的 WebP 尺寸、双击/Escape 结果和未处理异常、CSP 计数。
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

const [, , port, library] = process.argv;
assert(/^\d+$/.test(port) && +port > 0 && +port <= 65535 && library, 'Expected a CDP port and fixture path');

const cardSelector = '[data-asset-id]';
const dialogSelector = '[role=dialog][aria-label=快速预览]';
const fullSelector = 'img[data-quicklook-content=image][data-still-quality=full]';
const fallbackSelector = '[data-quicklook-content=fallback]';
const appOrigin = /^https?:\/\/tauri\.localhost(?::\d+)?(?:\/|$)|^tauri:\/\/localhost(?:\/|$)/;

function redact(text) {
  return String(text).replace(/https?:\/\/127\.0\.0\.1:\d+\/[^\s"'<>),]*/gi, '<isolated-loopback-url>');
}

async function until(description, probe, timeout = 30_000) {
  const end = Date.now() + timeout;
  do {
    const value = await probe();
    if (value) return value;
    await sleep(200);
  } while (Date.now() < end);
  throw new Error(`Timed out: ${description}`);
}

async function discover() {
  return until('isolated ClipEX page target', async () => {
    const http = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(2000) });
    assert(http.ok, 'CDP target discovery failed');
    const pages = (await http.json()).filter((target) => target.type === 'page' && appOrigin.test(target.url));
    assert(pages.length < 2, 'Expected only one ClipEX page in the isolated browser');
    return pages[0]?.webSocketDebuggerUrl;
  });
}

async function connect(endpoint, onEvent) {
  const url = new URL(endpoint);
  assert(url.protocol === 'ws:' && url.hostname === '127.0.0.1' && url.port === port,
    'CDP WebSocket is outside the isolated loopback endpoint');
  const ws = new WebSocket(url);
  const waiting = new Map();
  let next = 0;
  const closed = () => {
    for (const { reject } of waiting.values()) reject(new Error('Isolated CDP connection closed'));
  };
  ws.addEventListener('close', closed);
  ws.addEventListener('message', ({ data }) => {
    const message = JSON.parse(data);
    if (message.id === undefined) {
      onEvent(message);
      return;
    }
    const reply = waiting.get(message.id);
    if (message.error) reply?.reject(new Error(redact(message.error.message)));
    else reply?.resolve(message.result);
  });
  try {
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('CDP WebSocket connection timeout')), 5_000);
      ws.addEventListener('open', () => { clearTimeout(timer); resolve(); }, { once: true });
      ws.addEventListener('error', () => { clearTimeout(timer); reject(new Error('CDP connection failed')); }, { once: true });
    });
  } catch (error) {
    ws.close();
    throw error;
  }
  return {
    close: () => ws.close(),
    send: (method, params = {}, timeout = 10_000) => new Promise((resolve, reject) => {
      const id = ++next;
      const timer = setTimeout(() => {
        waiting.delete(id);
        reject(new Error(`CDP command timed out: ${method}`));
      }, timeout);
      const finish = (callback) => (value) => {
        clearTimeout(timer);
        waiting.delete(id);
        callback(value);
      };
      waiting.set(id, { resolve: finish(resolve), reject: finish(reject) });
      try { ws.send(JSON.stringify({ id, method, params })); }
      catch (error) { waiting.get(id).reject(error); }
    }),
  };
}

function isStillUrl(src, path) {
  if (!src) return false;
  const url = new URL(src);
  return url.protocol === 'http:' && url.hostname === '127.0.0.1' && url.port && url.pathname === path;
}

const responses = new Map();
const diagnostics = { unhandled: new Set(), csp: new Set(), warnings: new Set(), errors: new Set() };
const cspPattern = /content security policy|blocked[-_ ]?by[-_ ]?csp|violat\w*[^\n]*\bCSP\b/i;
function onEvent({ method, params }) {
  if (method === 'Network.responseReceived' &&
      ['/still-thumb', '/still-display'].some((path) => isStillUrl(params.response.url, path))) {
    const { url, status, mimeType, headers } = params.response;
    const contentType = Object.entries(headers).find(([name]) => name.toLowerCase() === 'content-type')?.[1];
    responses.set(url, { status, mimeType, contentType });
  } else if (method === 'Network.loadingFailed' && /csp/i.test(params.blockedReason ?? '')) {
    diagnostics.csp.add('Network blocked by CSP');
  } else if (method === 'Runtime.exceptionThrown') {
    const details = params.exceptionDetails;
    diagnostics.unhandled.add(redact(details.exception?.description ?? details.text));
  } else if (method === 'Log.entryAdded' || method === 'Runtime.consoleAPICalled') {
    const { text, level } = params.entry ?? {
      text: params.args.map((arg) => arg.value ?? arg.description ?? '').join(' '),
      level: params.type,
    };
    if (cspPattern.test(text)) diagnostics.csp.add(redact(text));
    if (level === 'warning') diagnostics.warnings.add(redact(text));
    if (level === 'error') diagnostics.errors.add(redact(text));
  }
}

// These functions run on the app page, not in Node; arguments are serialized below.
function readCard(file, selector, mode) {
  const candidates = [...document.querySelectorAll(selector)];
  const card = candidates.find((item) => [...item.querySelectorAll('[title]')].some((el) => el.title === file)
    || item.textContent.includes(file));
  if (!card) return null;
  if (mode === 'point') {
    card.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const imgOrThumb = card.querySelector('[data-thumb]') ?? card;
    const box = imgOrThumb.getBoundingClientRect();
    const x = Math.round((box.left + box.right) / 2);
    const y = Math.round((box.top + box.bottom) / 2);
    return card.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
  }
  const img = card.querySelector('[data-thumb] img');
  return img?.complete && img.naturalWidth ? [img.currentSrc, img.naturalWidth, img.naturalHeight] : null;
}

function readDialog(selector, content) {
  const dialog = document.querySelector(selector);
  if (!content) return Boolean(dialog);
  const element = dialog?.querySelector(content);
  if (!element) return null;
  if (!(element instanceof HTMLImageElement)) return element.textContent;
  return element.complete && element.naturalWidth
    ? [element.currentSrc, element.naturalWidth, element.naturalHeight] : null;
}

const cdp = await connect(await discover(), onEvent);
try {
  await cdp.send('Page.enable');
  await cdp.send('Runtime.enable');
  await cdp.send('Log.enable');
  await cdp.send('Network.enable');
  await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
  await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: `
    addEventListener('securitypolicyviolation', (event) =>
      console.error('Content Security Policy violation: ' + event.effectiveDirective));
    addEventListener('unhandledrejection', (event) => console.error('Unhandled rejection: ' + String(event.reason)));
  ` });

  const evaluate = async (fn, ...args) => {
    const expression = `(${fn.toString()})(${args.map((arg) => JSON.stringify(arg)).join(',')})`;
    const result = await cdp.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, 60_000);
    if (result.exceptionDetails) {
      const details = result.exceptionDetails;
      throw new Error(redact(details.exception?.description ?? details.text));
    }
    return result.result.value;
  };
  await until('Tauri IPC initialized', () => evaluate(() => Boolean(window.__TAURI_INTERNALS__?.invoke)));
  const scan = await evaluate(async (path) => {
    const { root_id: rootId } = await window.__TAURI_INTERNALS__.invoke('add_root', { path });
    if (!rootId) throw new Error('Failed to register isolated fixture library');
    return window.__TAURI_INTERNALS__.invoke('scan_root', { rootId, forceRehash: false });
  }, library);
  assert(scan, 'scan_root returned no scan result');

  const oldDocument = await evaluate(() => { window.__step11bBeforeReload = true; return window.location.href; });
  await cdp.send('Page.reload', { ignoreCache: true });
  await until('app reloaded after scan', async () => {
    try {
      return await evaluate((url) => location.href === url && !window.__step11bBeforeReload && Boolean(document.body), oldDocument);
    } catch (error) {
      if (/context|navigat/i.test(error.message)) return false;
      throw error;
    }
  });

  const open = async (file) => {
    const point = await until(`interactive visible card ${file}`, () => evaluate(readCard, file, cardSelector, 'point'));
    await cdp.send('Input.dispatchMouseEvent', { ...point, type: 'mouseMoved' });
    for (const clickCount of [1, 2]) {
      const click = { ...point, button: 'left', clickCount };
      await cdp.send('Input.dispatchMouseEvent', { ...click, type: 'mousePressed', buttons: 1 });
      await cdp.send('Input.dispatchMouseEvent', { ...click, type: 'mouseReleased', buttons: 0 });
    }
    await until(`double-click opens Quick Look for ${file}`, () => evaluate(readDialog, dialogSelector, null));
  };
  const escape = async (file) => {
    const key = { key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 };
    await cdp.send('Input.dispatchKeyEvent', { ...key, type: 'rawKeyDown' });
    await cdp.send('Input.dispatchKeyEvent', { ...key, type: 'keyUp' });
    await until(`Escape closes Quick Look for ${file}`, async () => !(await evaluate(readDialog, dialogSelector, null)));
  };
  const requireWebp = async (description, image, path, dimensions) => {
    const [src, width, height] = image;
    assert(isStillUrl(src, path), `${description}: wrong image route`);
    assert.deepEqual([width, height], dimensions, `${description}: unexpected natural dimensions`);
    const { mimeType, contentType } = await until(`${description} image response`, () => {
      const response = responses.get(src);
      return response?.status === 200 && response;
    }, 5000);
    assert.equal(mimeType, 'image/webp', `${description}: unexpected Chromium MIME type`);
    assert.equal(contentType?.toLowerCase(), 'image/webp', `${description}: unexpected Content-Type`);
    return `${width}x${height}`;
  };

  for (const extension of ['psd', 'exr']) {
    const file = `still.${extension}`;
    const card = await until(`${file} decoded card thumbnail`, () => evaluate(readCard, file, cardSelector, 'image'));
    const thumbSize = await requireWebp(`${file} card`, card, '/still-thumb', [360, 16]);
    await open(file);
    const full = await until(`${file} decoded Quick Look`, () => evaluate(readDialog, dialogSelector, fullSelector));
    const fullSize = await requireWebp(`${file} Quick Look`, full, '/still-display', [2048, 89]);
    const requestStatus = async (key, value) => {
      const url = new URL(full[0]);
      url.searchParams.set(key, value);
      return (await fetch(url, { method: 'HEAD', redirect: 'error' })).status;
    };
    assert.equal(await requestStatus('token', 'not-a-valid-token'), 403);
    assert.equal(await requestStatus('asset_id', 'not-a-uuid'), 404);
    assert.equal(await requestStatus('asset_id', '90000000-0000-4000-8000-000000000000'), 404);
    await escape(file);
    console.log(`${file}: card=image/webp ${thumbSize}; quicklook=image/webp ${fullSize}; double_click=ok; escape=ok; auth=403/404/404`);
  }

  for (const [base, reason] of [
    ['truncated', '无法解码该损坏/不兼容文件'],
    ['oversized', '文件分辨率超过安全预览上限'],
  ]) {
    for (const extension of ['psd', 'exr']) {
      const file = `${base}.${extension}`;
      await open(file);
      await until(`${file} friendly failure`, async () =>
        (await evaluate(readDialog, dialogSelector, fallbackSelector))?.includes(reason));
      assert.equal(await evaluate(readDialog, dialogSelector, fullSelector), null, `${file} unexpectedly rendered a full preview`);
      await escape(file);
      console.log(`${file}: fallback=${reason}; double_click=ok; escape=ok`);
    }
  }
  await sleep(300); // Allow final asynchronous browser diagnostics to arrive.
} finally {
  cdp.close();
  for (const message of diagnostics.errors) {
    if (message.startsWith('Unhandled rejection:')) diagnostics.unhandled.add(message);
  }
  for (const [kind, entries] of Object.entries(diagnostics)) {
    console.log(`cdp_${kind}=${entries.size}`);
    for (const entry of entries) console.log(`  ${entry}`);
  }
}
assert.equal(diagnostics.unhandled.size, 0, 'Unhandled page exception or promise rejection');
assert.equal(diagnostics.csp.size, 0, 'Content Security Policy violation');
