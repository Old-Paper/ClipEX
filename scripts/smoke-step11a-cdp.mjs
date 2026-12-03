// 职责：通过本地 WebView2 CDP 验证 STEP 11-A 的索引、缩略图、悬停和快速预览。
// 输入：隔离 Release 的 loopback CDP 端口、临时根目录与三份合成媒体。
// 输出：HTTP/实际解码尺寸、播放与定位证据、单例释放及控制台错误计数。
import assert from 'node:assert/strict';
import { join, normalize } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { armHoverTimer } from './smoke-step11a-hover.mjs';

const port = Number(process.argv[2]);
const root = process.argv[3];
assert(Number.isInteger(port) && port >= 1024 && port <= 65535 && root, 'Run via smoke-step11a.ps1');
const devtools = `http://127.0.0.1:${port}`;
const names = ['step11a-prores.mov', 'step11a-h264-pcm.mkv', 'step11a-hevc422.mp4'];
const title = '[role="dialog"][aria-label="快速预览"]';
const redact = (text) => String(text).replace(/https?:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\S+/gi, '[loopback URL]')
  .replace(/token=[\w-]+/gi, 'token=[redacted]');

async function until(label, check, timeout = 10000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await sleep(80);
  } while (Date.now() < deadline);
  throw new Error(`Timed out: ${label}`);
}

async function discovery(path) {
  try {
    const response = await fetch(`${devtools}${path}`, { signal: AbortSignal.timeout(1500) });
    return response.ok ? await response.json() : null;
  } catch {
    return null;
  }
}

function mainPage(target) {
  if (target.type !== 'page' || !target.webSocketDebuggerUrl) return false;
  const url = new URL(target.url);
  return url.hostname === 'tauri.localhost' || url.protocol === 'tauri:';
}

async function attach() {
  const target = await until('isolated WebView2 main page', async () => (await discovery('/json/list'))?.find(mainPage), 30000);
  const address = new URL(target.webSocketDebuggerUrl);
  assert.equal(address.port, String(port));
  assert(address.hostname === '127.0.0.1' || address.hostname === 'localhost', 'CDP is not local');
  const socket = new WebSocket(address);
  const pending = new Map();
  const errors = [];
  const responses = new Map();
  let number = 0;
  socket.addEventListener('message', ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.id) {
      pending.get(msg.id)?.(msg);
      return;
    }
    const params = msg.params;
    if (msg.method === 'Network.responseReceived') responses.set(params.response.url, params.response);
    if (msg.method === 'Runtime.exceptionThrown') {
      errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    }
    if (msg.method === 'Runtime.consoleAPICalled' && ['error', 'assert'].includes(params.type)) {
      errors.push(params.args.map(({ value, description, type }) => value ?? description ?? type).join(' '));
    }
    if (msg.method === 'Log.entryAdded' && params.entry.level === 'error') errors.push(params.entry.text);
  });
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => { socket.close(); reject(new Error('CDP connection timed out')); }, 5000);
    socket.addEventListener('open', () => { clearTimeout(timer); resolve(); }, { once: true });
    socket.addEventListener('error', () => { clearTimeout(timer); reject(new Error('CDP connection failed')); }, { once: true });
  });
  function send(method, params = {}, timeout = 5000) {
    return new Promise((resolve, reject) => {
      const id = ++number;
      const timer = setTimeout(() => { pending.delete(id); reject(new Error(`CDP ${method} timed out`)); }, timeout);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        pending.delete(id);
        if (msg.error) reject(new Error(`${method}: ${msg.error.message}`));
        else resolve(msg.result);
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(fn, ...args) {
    const response = await send('Runtime.evaluate', {
      expression: `(${fn})(${args.map((arg) => JSON.stringify(arg)).join(',')})`,
      awaitPromise: true, returnByValue: true, userGesture: false,
    }, 90000);
    if (response.exceptionDetails) {
      throw new Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
    }
    return response.result.value;
  }
  return { send, evaluate, errors, responses, close: () => socket.close() };
}

function state(dialogSelector) {
  const v = document.querySelector('video[data-singleton]');
  if (!v) return null;
  const dialog = document.querySelector(dialogSelector);
  const quality = v.getVideoPlaybackQuality();
  const slider = document.querySelector('input[data-live-seek]');
  const url = v.hasAttribute('src') ? new URL(v.src) : null;
  const loopback = url?.protocol === 'http:' && url.hostname === '127.0.0.1' && url.pathname === '/media';
  const progress = parseFloat(document.querySelector('[data-hover-progress="video"]')?.style.getPropertyValue('--hover-percent'));
  return {
    width: v.videoWidth, height: v.videoHeight, time: v.currentTime, duration: v.duration,
    src: v.hasAttribute('src'), ready: v.readyState, paused: v.paused, seeking: v.seeking,
    loopback, streamMode: loopback ? url.searchParams.get('mode') : null,
    start: loopback ? Number(url.searchParams.get('t')) : null,
    seekableEnd: v.seekable.length ? v.seekable.end(v.seekable.length - 1) : null,
    error: v.error?.code ?? null, frames: quality.totalVideoFrames - quality.droppedVideoFrames,
    progress, virtualTime: slider ? Number(slider.value) / 1000 : null,
    liveDuration: slider ? Number(slider.max) / 1000 : null,
    dialog: dialog?.querySelector('header')?.textContent ?? null,
    fallback: dialog?.querySelector('[data-quicklook-content="fallback"] p')?.textContent ?? null,
    media: [document.querySelectorAll('video').length, document.querySelectorAll('audio').length,
      document.querySelectorAll('[data-asset-id] :is(video, audio)').length],
  };
}

function cardTarget(filename, fraction) {
  const card = [...document.querySelectorAll('[data-asset-id]')].find((el) =>
    [...el.querySelectorAll('[title]')].some((label) => label.title === filename));
  const box = card?.querySelector('[data-thumb]');
  if (!box) return null;
  const r = box.getBoundingClientRect();
  const x = Math.round(r.left + fraction * r.width);
  const y = Math.round(r.top + 0.4 * r.height);
  return card.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
}

function thumbs(filenames) {
  return filenames.map((name) => {
    const label = [...document.querySelectorAll('[data-asset-id] [title]')].find((el) => el.title === name);
    const img = label?.closest('[data-asset-id]')?.querySelector('[data-thumb] img');
    return img?.complete && img.naturalWidth > 0 ? [img.currentSrc, img.naturalWidth, img.naturalHeight] : null;
  });
}

const cdp = await attach();
const { send, evaluate, errors, responses } = cdp;
const snapshot = () => evaluate(state, title);
const beforeClose = () => evaluate(() => document.querySelector('[role="dialog"][aria-label="快速预览"]') === null);
const clean = (s) => s && !s.src && s.paused && s.ready === 0 && s.dialog === null;
const mouse = (type, point, rest = {}) => send('Input.dispatchMouseEvent', { type, ...point, ...rest });
const away = () => mouse('mouseMoved', { x: 8, y: 8 });
async function key(key, code, windowsVirtualKeyCode) {
  const params = { key, code, windowsVirtualKeyCode };
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...params });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', ...params });
}

function decoded(s) {
  assert(s.width > 0 && s.height > 0 && s.width / s.height > 1.7 && s.width / s.height < 1.9,
    `No decoded 16:9 video: ${JSON.stringify(s)}`);
  if (s.dialog) assert(Math.abs((s.liveDuration ?? s.duration) - 10) < 0.5,
    `Unexpected duration: ${JSON.stringify(s)}`);
  assert.deepEqual(s.media, [1, 1, 0], 'Only the window singletons may hold media');
}

async function playback(name, mode) {
  const result = await until(`${name} ${mode} decoding and playback`, async () => {
    const s = await snapshot();
    if (!s || s.ready < 2 || s.paused || !s.src || !s.width || s.time < 0.35 || s.frames < 2) return null;
    if (mode === 'hover' ? s.dialog !== null || !(s.progress > 0) : !s.dialog?.includes(name)) return null;
    return s;
  }).catch(async (error) => { throw new Error(`${error.message}: ${JSON.stringify(await snapshot())}`); });
  decoded(result);
  return result;
}

async function quickSeek(name, before, fraction) {
  const live = before.liveDuration !== null;
  if (live) {
    const slider = await until(`${name} live range control`, () => evaluate((ratio) => {
      const input = document.querySelector('input[data-live-seek]');
      if (!input || input.disabled) return null;
      const rect = input.getBoundingClientRect();
      if (rect.width < 100) return null;
      const x = Math.round(rect.left + rect.width * ratio);
      const y = Math.round(rect.top + rect.height / 2);
      return document.elementFromPoint(x, y) === input ? { x, y } : null;
    }, fraction));
    await click(slider, 1);
  } else {
    // Exercise native range decoding without depending on the WebView2 controls skin.
    await evaluate((ratio) => {
      const v = document.querySelector('video[data-singleton]');
      v.currentTime = v.duration * ratio;
    }, fraction);
  }
  const target = fraction * (before.liveDuration ?? before.duration);
  const first = await until(`${name} QuickLook seek-to-${fraction}`, async () => {
    const s = await snapshot();
    if (!s || s.ready < 2 || s.seeking || s.paused || !s.src || !s.width || s.frames < 2) return null;
    const time = live ? s.virtualTime : s.time;
    if (time === null || time < target - 0.55 || time > target + 1.25 || s.time < 0.12) return null;
    if (live && Math.abs(s.start - target) > 0.55) return null;
    return s;
  });
  return until(`${name} QuickLook decoded progress after seek`, async () => {
    const later = await snapshot();
    if (!later || later.width !== first.width || later.ready < 2 || later.paused || later.time <= first.time + 0.12) return null;
    if (live && later.virtualTime < first.virtualTime + 0.12) return null;
    return later;
  });
}

async function click(point, clickCount) {
  await mouse('mousePressed', point, { button: 'left', buttons: 1, clickCount });
  await mouse('mouseReleased', point, { button: 'left', buttons: 0, clickCount });
}

async function smokeVideo(name) {
  await away();
  const card = await until(`${name} clickable card`, () => evaluate(cardTarget, name, 0.35));
  assert(await evaluate(armHoverTimer, name), 'Could not arm hover measurement');
  await mouse('mouseMoved', card);
  const hover = await playback(name, 'hover');
  const delay = await evaluate(() => window.__step11aHoverTimer.elapsed);
  assert(delay >= 179, `Expected ≥180ms dwell (1ms timer tolerance), got ${delay}ms`);
  await away();
  await until(`${name} release on pointer leave`, async () => clean(await snapshot()));
  await click(card, 1);
  await click(card, 2);
  const quick = await playback(name, 'QuickLook');
  const expectLive = name !== 'step11a-h264-pcm.mkv';
  assert(hover.loopback && hover.streamMode === 'hover' && quick.loopback && quick.streamMode === 'quicklook',
    'Expected loopback /media preview modes');
  assert.equal(quick.liveDuration !== null, expectLive, 'Unexpected live/cache route');
  if (!expectLive) assert(Math.abs(quick.seekableEnd - 10) < 0.5, 'Cached MP4 must be seekable to its full duration');
  const sought = await quickSeek(name, quick, 0.65);
  await away();
  await key('Escape', 'Escape', 27);
  await until(`${name} release on Escape`, async () => clean(await snapshot()));
  console.log(`${name}: hover dwell-to-src ${delay.toFixed(1)}ms, ${hover.width}x${hover.height}, ${hover.frames} frames, ${hover.time.toFixed(2)}s, ` +
    `progress ${hover.progress.toFixed(1)}%; QuickLook ${quick.width}x${quick.height}, ${quick.frames} frames, ` +
    `${quick.time.toFixed(2)}s, ${quick.liveDuration ? 'live UI' : `native media (duration ${quick.duration}s, seekable end ${quick.seekableEnd}s)`} seek ` +
    `${(sought.virtualTime ?? sought.time).toFixed(2)}s; both released`);
}

try {
  await Promise.all([send('Runtime.enable'), send('Network.enable'), send('Log.enable'), send('Page.enable')]);
  const version = await discovery('/json/version');
  console.log(`WebView2 CDP: ${version?.Browser ?? 'unknown'}`);
  await until('Tauri IPC ready', () => evaluate(() => Boolean(window.__TAURI_INTERNALS__?.invoke)));
  async function invoke(command, args = {}) {
    const { value, error } = await evaluate(async (name, payload) => {
      try { return { value: await window.__TAURI_INTERNALS__.invoke(name, payload) }; }
      catch (err) { return { error: err }; }
    }, command, args);
    if (error) throw new Error(`${command}: ${JSON.stringify(error)}`);
    return value;
  }
  const paths = await invoke('runtime_paths');
  const canonical = (p) => normalize(p.replace(/^\\\\\?\\/, '')).toLowerCase();
  assert.equal(canonical(paths.thumbs_root_dir), canonical(join(root, 'data', 'thumbs')), 'IPC is not using isolated thumbs');
  const settings = await invoke('get_settings');
  assert('close_to_tray' in settings, 'Missing close_to_tray setting');
  await invoke('update_settings', { settings: { ...settings, close_to_tray: false } });
  assert.deepEqual(await invoke('list_roots'), [], 'Isolation directory unexpectedly contains roots');
  const mounted = await invoke('add_root', { path: join(root, 'library') });
  const summary = await invoke('scan_root', { rootId: mounted.root_id, forceRehash: false });
  assert.equal(summary.indexed, names.length, JSON.stringify(summary));
  console.log(`scan: ${JSON.stringify(summary)}`);
  await send('Page.reload', { ignoreCache: true });
  const thumbnails = await until('thumbnails after page reload', async () => {
    const items = await evaluate(thumbs, names).catch(() => null);
    return items?.every(Boolean) ? items : null;
  });
  for (const [i, [url, width, height]] of thumbnails.entries()) {
    const response = await until(`${names[i]} thumbnail HTTP`, () => responses.get(url));
    assert.equal(response.status, 200);
    assert.equal(response.mimeType, 'image/webp');
    assert.equal(Math.max(width, height), 320);
    console.log(`${names[i]} thumbnail: HTTP ${response.status} ${response.mimeType} ${width}x${height}`);
  }
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  const failures = [];
  for (const name of names) {
    try { await smokeVideo(name); }
    catch (error) {
      failures.push(redact(error.message));
      console.error(`${name}: ${redact(error.message)}`);
      await away();
      if (!(await beforeClose())) await key('Escape', 'Escape', 27);
    }
  }
  assert.deepEqual(errors.map(redact), [], 'WebView2 reported console or uncaught errors');
  console.log('WebView2 console errors and uncaught exceptions: 0');
  assert.deepEqual(failures, [], 'One or more media interactions failed');
} finally {
  cdp.close();
}
