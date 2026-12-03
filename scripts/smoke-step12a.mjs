// 职责：验收专业素材规格、可听预览、统一音量与重启持久化。
// 输入：隔离 WebView2 CDP 端口、合成素材路径和运行阶段。
// 输出：来自真实挂载素材、浏览器媒体/音频图和可信滚轮输入的断言结果。
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';
import { observeAudio } from './smoke-step12a-audio.mjs';
import { card, center, connect, until } from './smoke-step12a-cdp.mjs';

const [, , port, library, phase] = process.argv;
assert(/^\d+$/.test(port) && +port > 0 && +port <= 65535 && library && ['primary', 'restart'].includes(phase));
const settings = '[aria-label="设置"]';
const normalization = 'input[data-preview-normalization]';
const speaker = (where) => `[data-volume-speaker="${where}"]`;
const dialog = '[role=dialog][aria-label="快速预览"]';
const search = 'input[aria-label="搜索文件名、标签、备注和本地 AI 摘要"]';
const names = ['probe-audio.wav', 'probe-video.mp4', 'probe-image.png', 'probe-broken.wav'];
const forbidden = /索引路径|(?:缩略图|波形)(?:状态|生成)|待生成|生成失败|thumb_status|asset_id|fingerprint|indexed[_ -]path|ffmpeg|ffprobe|sqlite|127\.0\.0\.1|probe[_ -]status/i;

function inspectSpecs(file) {
  const section = document.querySelector('[data-testid=inspector-specs]');
  const inspector = document.querySelector('[data-testid=inspector]');
  if (!section || !inspector || !['ready', 'unavailable'].includes(section.dataset.state)) return null;
  if (inspector.querySelector('[data-testid=inspector-filename]')?.textContent.trim() !== file) return null;
  const fields = Object.fromEntries([...section.querySelectorAll('[data-spec]')].map((row) =>
    [row.dataset.spec, (row.querySelector('dd') ?? row).textContent.trim()]));
  const controls = {};
  for (const id of ['reveal-in-explorer', 'copy-file-path', 'open-in-system']) {
    const button = inspector.querySelector(`[data-testid="${id}"]`);
    controls[id] = Boolean(button && !button.disabled);
  }
  return { fields, controls, quality: inspector.querySelector('[data-testid=audio-quality]')?.textContent.trim(),
    text: inspector.innerText, note: Boolean(inspector.querySelector('#asset-note')) };
}

function readPrefs() {
  return JSON.parse(localStorage.getItem('clipex.preview-audio') ?? 'null');
}

function readSpeaker(selector) {
  const button = document.querySelector(selector);
  return button ? { percent: +button.dataset.volumePercent, muted: button.getAttribute('aria-pressed') === 'true' } : null;
}

function gridState() {
  const item = document.querySelector('[data-asset-id]');
  const grid = item?.parentElement?.parentElement;
  if (!(grid instanceof HTMLElement) || getComputedStyle(grid).overflowY !== 'auto') return null;
  return { top: grid.scrollTop, height: grid.clientHeight, scrollHeight: grid.scrollHeight };
}

const cdp = await connect(port, observeAudio);
const { evaluate, click, move, key, mouse, send } = cdp;
const point = (selector) => until(`hittable ${selector}`, () => evaluate(center, selector));
const clickSelector = async (selector) => click(await point(selector));
const escape = () => key('Escape', 'Escape', 27);
const prefs = () => evaluate(readPrefs);
const getSpeaker = (where) => evaluate(readSpeaker, speaker(where));
const away = { x: 600, y: 20 };

async function searchFor(text, first) {
  await clickSelector(search);
  const selectAll = { key: 'a', code: 'KeyA', windowsVirtualKeyCode: 65, modifiers: 2 };
  await send('Input.dispatchKeyEvent', { ...selectAll, type: 'rawKeyDown' });
  await send('Input.dispatchKeyEvent', { ...selectAll, type: 'keyUp' });
  await send('Input.insertText', { text });
  if (first) await until(`filtered card ${first}`, () => evaluate(card, first, 'present'));
  // A virtual row can still belong to the outgoing render until the query settles.
  await until(`filter ${text}`, () => evaluate((placeholder, prefix) => {
    const value = document.querySelector(placeholder)?.value;
    const files = [...document.querySelectorAll('[data-asset-id]')].map((el) => el.querySelector('span.truncate[title]')?.title ?? '');
    return value === prefix && files.length && files.every((file) => file.startsWith(prefix));
  }, search, text));
}

const cardPoint = (file) => until(`visible card ${file}`, () => evaluate(card, file, 'point'));

async function openPreviewSettings() {
  await clickSelector(settings);
  const tab = '#settings-tab-preview';
  await until('native Settings dialog open', () => evaluate(() => Boolean(document.querySelector('dialog[open]'))));
  for (let tries = 0; tries < 3; tries++) {
    if (await evaluate((selector) => document.querySelector(selector)?.getAttribute('aria-selected') === 'true', tab)) break;
    await clickSelector(tab);
    await sleep(150);
  }
  assert.equal(await evaluate((selector) => document.querySelector(selector)?.getAttribute('aria-selected'), tab), 'true');
  return until('normalization checkbox', () => evaluate((selector) => {
    const input = document.querySelector(selector);
    return input ? { checked: input.checked } : null;
  }, normalization));
}

async function specs() {
  await searchFor('probe-', names[0]);
  const expect = (fields, key, value) => assert.match(fields[key] ?? '', value, `Unexpected ${key}: ${fields[key]}`);
  for (const file of names) {
    await click(await cardPoint(file));
    await move(away);
    const { fields, controls, quality, text, note } = await until(`${file} specs`, async () => {
      const result = await evaluate(inspectSpecs, file);
      return result?.note && Object.values(result.controls).every(Boolean) ? result : null;
    });
    assert.doesNotMatch(text, forbidden);
    assert(Object.values(controls).every(Boolean), `${file} missing existing file actions`);
    assert(note, `${file} missing editable notes`);
    expect(fields, 'file-size', /[1-9]/);
    expect(fields, 'modified', file === names[3] ? /^—$/ : /\d{4}/);
    if (file.endsWith('audio.wav')) {
      expect(fields, 'sample-rate', /48(?:[.,]0)?\s*kHz|48[ ,]?000\s*Hz/i);
      expect(fields, 'channels', /2|立体声/i);
      expect(fields, 'bit-depth', /24/);
      expect(fields, 'audio-codec', /PCM/i);
      expect(fields, 'duration', /0:12|12\s*[秒s]/);
      expect(fields, 'loudness', /^-[567](?:\.\d+)?\s*LUFS/i);
      assert.match(quality ?? '', /无损/);
    } else if (file.endsWith('.mp4')) {
      expect(fields, 'resolution', /640\s*[×x]\s*360.*16:9/);
      expect(fields, 'frame-rate', /29[.,]97/);
      expect(fields, 'video-codec', /H\.?264|AVC/i);
      expect(fields, 'audio-track', /AAC/i);
      expect(fields, 'bit-depth', /8\s*bit.*4:2:0/i);
    } else if (file.endsWith('.png')) {
      expect(fields, 'resolution', /640\s*[×x]\s*360/);
      expect(fields, 'alpha', /Alpha/i);
      expect(fields, 'bit-depth', /8/);
    } else {
      expect(fields, 'sample-rate', /^—$/);
      expect(fields, 'channels', /^—$/);
    }
    console.log(`specs ${file}: ${JSON.stringify({ fields, quality })}; forbidden=0; editor_actions=ok`);
  }
}

async function audible(file, kind, normalize, forceNative = false) {
  await click(await cardPoint(file), 2);
  await until(`${file} Quick Look open`, () => evaluate((selector) => Boolean(document.querySelector(selector)), dialog));
  const playing = () => evaluate((type) => window.__step12aAudio(type), kind);
  const state = await until(`${file} actual source and advancing playback`, async () => {
    const result = await playing();
    return result?.hasSource && result.ready >= 2 && !result.paused && !result.muted && result.time > 0.2 ? result : null;
  });
  // A direct source may deliberately use HTMLMediaElement volume instead of CORS-silenced Web Audio.
  let route;
  if (state.readings.length) {
    const signal = await until(`${file} audible PCM through normalization gain and limiter`, async () => {
      const result = await playing();
      return result?.readings.find((tap) => tap.state === 'running' && tap.rms > 0.0005 && tap.limiter &&
        (kind === 'audio' ? tap.normalizationGain < 0.7 : tap.normalizationGain > 1.3));
    });
    assert.equal(signal.volumeGain, (await getSpeaker('toolbar')).percent / 100);
    route = `WebAudio rms=${signal.rms.toFixed(6)} normalization_gain=${signal.normalizationGain.toFixed(4)} limiter=on volume_gain=${signal.volumeGain}`;
  } else {
    const percent = (await getSpeaker('toolbar')).percent;
    assert(state.volume > 0 && state.volume <= percent / 100 + 0.001,
      `HTMLMediaElement fallback increased or muted volume: ${state.volume}`);
    route = `HTMLMediaElement fallback volume=${state.volume.toFixed(4)}`;
  }
  if (forceNative) {
    assert.equal(state.readings.length, 0, 'forced fallback unexpectedly attached Web Audio');
    assert(await evaluate(() => window.__step12aForcedNativeAttempts > 0), 'graph failure was not injected');
    const native = await until('fallback attenuates loud source using measured LUFS', async () => {
      const result = await playing();
      return result?.volume > 0.10 && result.volume < 0.15 && !result.muted && result;
    });
    route = `HTMLMediaElement simulated attach failure volume=${native.volume.toFixed(4)}`;
  }
  assert(await getSpeaker('quicklook'), `${file} no Quick Look speaker`);
  if (kind === 'video') assert(await evaluate(() => Boolean(document.querySelector('[data-video-seek]'))));
  console.log(`playback ${file}: ${route}; normalization=${normalize}; source=${state.route}; currentTime=${state.time.toFixed(3)}s`);
  await move(away);
  await clickSelector(`${dialog} button[aria-label="关闭"]`);
  await move(away);
  let released;
  try {
    await until(`${file} releases singleton`, async () => {
      released = await playing();
      return !released || (!released.sourceAttribute && released.paused && released.ready === 0 && released.time === 0);
    });
  } catch (error) {
    throw new Error(`${error.message}; singleton=${JSON.stringify(released)}`);
  }
}

async function wheelAndMute() {
  await searchFor('wheel-');
  const before = await until('scroll-capable grid at top', async () => {
    const grid = await evaluate(gridState);
    return grid?.top === 0 && grid.scrollHeight > grid.height + 30 ? grid : null;
  });
  const initial = await getSpeaker('toolbar');
  assert(initial && initial.percent >= 10 && !initial.muted);
  const anchor = await until('top-row wheel fixture', () => evaluate(() => {
    const thumb = document.querySelector('[data-asset-id] [data-thumb]');
    if (!thumb) return null;
    const rect = thumb.getBoundingClientRect();
    return { x: Math.floor(rect.left + rect.width / 2), y: Math.floor(rect.top + rect.height / 2) };
  }));
  await move(anchor);
  const hoverBubble = `${speaker('hover')} [data-volume-feedback]`;
  const wheel = async (deltaY = 80) => {
    const target = await point(speaker('hover'));
    await move(target);
    await mouse(target, 'mouseWheel', { deltaX: 0, deltaY });
  };
  assert.equal(await evaluate((selector) => Boolean(document.querySelector(selector)), hoverBubble), false);
  await wheel();
  await until('one wheel notch decreases shared volume by exactly 5 points', async () =>
    (await getSpeaker('hover'))?.percent === initial.percent - 5);
  const decreased = initial.percent - 5;
  assert.equal((await getSpeaker('toolbar')).percent, decreased);
  assert.equal(await evaluate((selector) => document.querySelector(selector)?.textContent.trim(), hoverBubble), `${decreased}%`);
  await sleep(200);
  const after = await evaluate(gridState);
  assert.equal(after.top, 0, 'wheel leaked into actual scroll-capable grid');
  await clickSelector(speaker('hover'));
  await until('speaker click mutes', async () => (await getSpeaker('toolbar'))?.muted);
  await clickSelector(speaker('hover'));
  await until('speaker click restores prior nonzero volume', async () => {
    const state = await getSpeaker('toolbar');
    return state?.percent === decreased && !state.muted;
  });
  for (let percent = decreased - 5; percent >= 0; percent -= 5) {
    await wheel();
    await until(`wheel sets ${percent}%`, async () => (await getSpeaker('toolbar'))?.percent === percent);
  }
  const zero = await until('zero volume mutes and persists', async () => {
    const state = await prefs();
    return state?.percent === 0 && state?.muted ? state : null;
  });
  assert.equal(zero.lastNonzero, 5);
  await wheel(-80);
  await until('wheel up from muted starts at 5%', async () => {
    const value = await getSpeaker('toolbar');
    return value?.percent === 5 && !value.muted;
  });
  await wheel();
  await until('zero is persisted for restart', async () => (await prefs())?.percent === 0);
  console.log(`wheel: ${initial.percent}->${decreased}->0->5->0; grid_scrollTop=${before.top}->${after.top}; grid=${after.height}/${after.scrollHeight}px; click_restore=${decreased}; zero=${JSON.stringify(zero)}`);
}

try {
  await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 740, deviceScaleFactor: 1, mobile: false });
  await cdp.reload();
  if (phase === 'primary') {
    const scan = await evaluate(async (path) => {
      const { root_id: rootId } = await window.__TAURI_INTERNALS__.invoke('add_root', { path });
      return window.__TAURI_INTERNALS__.invoke('scan_root', { rootId, forceRehash: false });
    }, library);
    assert(scan, 'scan_root gave no result');
    await cdp.reload();
    await specs();
    const original = await openPreviewSettings();
    console.log(`normalization initial=${original.checked}`);
    if (!original.checked) await clickSelector(normalization);
    await until('enabled normalization persists to storage', async () => (await prefs())?.normalize === true);
    await escape();
    await audible(names[0], 'audio', true);
    await audible(names[1], 'video', true);
    if (process.env.CLIPEX_SMOKE_NATIVE_FALLBACK === '1') {
      await cdp.reload(); // A fresh singleton has not already been redirected into Web Audio.
      await searchFor('probe-', names[0]);
      await evaluate(() => { window.__step12aForceNative = true; });
      await audible(names[0], 'audio', true, true);
    }
    await wheelAndMute();
  } else {
    assert((await openPreviewSettings()).checked, 'Preview normalization toggle did not survive application restart');
    await escape();
    assert.deepEqual(await getSpeaker('toolbar'), { percent: 0, muted: true });
    assert.equal((await prefs()).lastNonzero, 5);
    await clickSelector(speaker('toolbar'));
    const restored = await until('clicking unmute at explicit zero restores 5% after restart', async () => {
      const value = await prefs();
      return value?.percent === 5 && !value?.muted && value;
    });
    console.log(`restart: normalization=on; initial_zero=muted; restored=${restored.percent}; persisted=${JSON.stringify(restored)}`);
  }
  await evaluate(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const current = await invoke('get_settings');
    await invoke('update_settings', { settings: { ...current, close_to_tray: false } });
  });
  await sleep(2500); // Let the isolated WebView flush renderer storage before native close.
} finally {
  cdp.close();
  for (const [kind, messages] of Object.entries(cdp.diagnostics)) {
    console.log(`cdp_${kind}=${messages.size}`);
    for (const text of messages) console.log(`  ${text}`);
  }
}
for (const [kind, messages] of Object.entries(cdp.diagnostics)) assert.equal(messages.size, 0, `Unexpected CDP ${kind}`);
