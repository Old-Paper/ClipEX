// 职责：验证真实素材网格解码结果、预览帧推进和中文错误入口。
// 输入：已经核验 Job 归属的 WebView2 页面、独立的真实媒体库。
// 输出：源状态、逐素材 UI/帧计数与缺引擎时的设置跳转证据。
import assert from 'node:assert/strict';
import { join, normalize } from 'node:path';
import { names } from './media-desktop-fixtures.mjs';
import { invoke } from './phase4-ui.mjs';
import { until } from './smoke-step12d-cdp.mjs';
const card = name => `[data-asset-id][aria-label="${name}"]`;
const dialog = '[role="dialog"][aria-label="快速预览"]';
const engine = '[data-media-engine]';
const closeSettings = '[aria-label="关闭设置"]';

async function press(page, sel, text, double = false) {
  // Do not steal the physical mouse. Only activate the rendered, hit-tested control.
  await page.wait(`actionable ${sel} ${text ?? ''}`, (sel, text, double) => {
    const node = [...document.querySelectorAll(sel)].find(n => !n.disabled && (!text || n.textContent.includes(text)));
    if (!node) return false;
    node.scrollIntoView({ block: 'center' });
    const r = node.getBoundingClientRect();
    if (!r.width || !r.height || !node.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2))) return false;
    if (double) node.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 }));
    else node.click();
    return true;
  }, sel, text ?? null, double);
}

async function openEngine(page) {
  await press(page, '[data-testid="open-settings"]');
  await press(page, '#settings-tab-preview');
}

async function engineState(page, available) {
  const result = await page.wait('both detected tool sources', (sel, expected) => {
    const panel = document.querySelector(sel);
    if (!panel || !panel.getClientRects().length) return false;
    const sources = ['ffmpeg', 'ffprobe'].map(tool => panel.querySelector(`[data-engine-source="${tool}"]`)?.innerText);
    return sources.every(source => source && (expected ? /侧车|随包|内置|随附/.test(source) : /未找到|缺失|不可用|未检测/.test(source)))
      && { sources, text: panel.innerText };
  }, engine, available);
  for (const text of ['重新检测', '手动指定路径', '恢复默认侧车']) assert(result.text.includes(text), result.text);
  return result;
}

async function negative(page) {
  const failures = [];
  for (const [scope, kind] of [[card(names[0]), '缩略图'], [card(names[2]), '波形'], [dialog, '预览']]) {
    if (scope === dialog) await press(page, card(names[0]), undefined, true);
    const reason = await page.wait(`中文 ${kind} 原因`, (sel, kind) => {
      const target = document.querySelector(sel);
      const text = (kind === '预览' ? target?.querySelector('[data-quicklook-content="fallback"] p') : target?.querySelector('[data-derived-fault] span'))?.innerText;
      return text && (kind === '预览' || text.includes(kind)) && /FFmpeg|FFprobe/i.test(text) && /未|缺|不可|无法|失败/.test(text) && text;
    }, scope, kind);
    await press(page, `${scope} button`, '媒体引擎设置');
    await engineState(page, false);
    assert.equal(await page.eval(sel => !!document.querySelector(sel), dialog), false);
    await press(page, closeSettings);
    failures.push({ kind, reason, navigated: true });
  }
  return { failures };
}

// Inspect compositor pixels, not cross-origin image bytes or a regenerated waveform.
async function visiblePixels(page, selector) {
  const clip = await page.eval(sel => {
    const el = document.querySelector(sel);
    const r = el.getBoundingClientRect();
    const x = r.left + r.width * 0.22, y = r.top + r.height * 0.15;
    if (!el.contains(document.elementFromPoint(x + r.width * 0.28, y + r.height * 0.35))) return null;
    return { x: x + window.scrollX, y: y + window.scrollY, width: r.width * 0.56, height: r.height * 0.70, scale: 1 };
  }, selector);
  assert(clip, 'visible image must not be occluded');
  const { data } = await page.send('Page.captureScreenshot', { format: 'png', clip });
  const stats = await page.eval(async encoded => {
    const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const ctx = canvas.getContext('2d');
    ctx.drawImage(bitmap, 0, 0);
    const { data: rgba } = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
    const bins = new Set(); let min = 255, max = 0;
    for (let i = 0; i < rgba.length; i += 4) {
      const [r, g, b] = [rgba[i], rgba[i + 1], rgba[i + 2]];
      bins.add((r >> 4) * 256 + (g >> 4) * 16 + (b >> 4));
      const luma = (r + g + b) / 3;
      min = Math.min(min, luma); max = Math.max(max, luma);
    }
    bitmap.close();
    return { colors: bins.size, contrast: Math.round(max - min) };
  }, data);
  assert(stats.colors >= 2 && stats.contrast >= 28, 'compositor captured only a blank placeholder');
  return stats;
}

async function positive(page) {
  const thumbs = [];
  for (const name of names) {
    const info = await page.wait(`rendered image: ${name}`, sel => {
      const img = document.querySelector(`${sel} [data-thumb] img`);
      if (!img?.complete || !img.naturalWidth) return false;
      img.scrollIntoView({ block: 'nearest' });
      const r = img.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && { width: img.naturalWidth, height: img.naturalHeight,
        displayed: [r.width, r.height], url: img.currentSrc };
    }, card(name));
    assert.deepEqual([info.width, info.height], name === names[2] ? [320, 180] : [180, 320]);
    assert(/\.webp$/i.test(info.url), 'expected generated WebP');
    const pixels = await visiblePixels(page, `${card(name)} [data-thumb] img`);
    thumbs.push({ name, width: info.width, height: info.height, displayed: info.displayed, pixels });
  }
  const frames = [];
  for (const name of names.slice(0, 2)) {
    await press(page, card(name), undefined, true);
    const sample = () => page.eval((selector, name) => {
      const modal = document.querySelector(selector);
      if (!modal?.innerText.includes(name)) return false;
      const v = document.querySelector('video[data-singleton]');
      const q = v?.getVideoPlaybackQuality();
      if (!v || !q || v.paused || v.error || v.readyState < 2 || v.currentTime <= 0 || !v.videoWidth) return false;
      return { width: v.videoWidth, height: v.videoHeight, time: v.currentTime,
        decoded: q.totalVideoFrames - q.droppedVideoFrames,
        route: new URL(v.currentSrc).hostname === '127.0.0.1' ? 'loopback' : 'asset' };
    }, dialog, name);
    const first = await until(`${name} initial decoded frames`, async () => { const s = await sample(); return s?.decoded >= 1 && s; });
    const next = await until(`${name} advancing presented frames`, async () => {
      const s = await sample(); return s?.decoded > first.decoded && s.time > first.time + 0.12 && s;
    });
    assert.deepEqual([next.width, next.height], [216, 384]);
    assert.equal(next.route, 'loopback', '10-bit source did not use constrained live transcode');
    const presented = await page.eval(async () => {
      const v = document.querySelector('video[data-singleton]');
      const observed = [];
      for (let i = 0; i < 2; i++) observed.push(await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('no frame presented to compositor')), 1500);
        v.requestVideoFrameCallback((_, frame) => {
          clearTimeout(timer); resolve({ frames: frame.presentedFrames, time: frame.mediaTime });
        });
      }));
      return observed;
    });
    assert(presented[1].frames > presented[0].frames && presented[1].time > presented[0].time);
    const pixels = await visiblePixels(page, 'video[data-singleton][data-quicklook-zoom]');
    frames.push({ name, first, next, presented, pixels });
    await press(page, `${dialog} [aria-label*="关闭"]`);
  }
  return { thumbs, frames };
}

export async function exercise(page, { root, library, mode }) {
  const canonical = p => normalize(p.replace(/^\\\\\?\\/, '')).toLowerCase();
  assert.equal(canonical((await invoke(page, 'runtime_paths')).thumbs_root_dir), canonical(join(root, 'data', 'thumbs')));
  assert.deepEqual(await invoke(page, 'list_roots'), []);
  const settings = await invoke(page, 'get_settings');
  await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  const { root_id: rootId } = await invoke(page, 'add_root', { path: library });
  const summary = await invoke(page, 'scan_root', { rootId, forceRehash: false });
  assert.equal(summary.indexed, 3, JSON.stringify(summary));
  await page.send('Page.reload', { ignoreCache: true });
  for (const name of names) await page.wait(`indexed card ${name}`, sel => !!document.querySelector(sel), card(name));
  const browser = await page.eval(() => navigator.userAgent);
  if (mode === 'preflight') return { summary, browser, preflightOnly: true };
  await openEngine(page);
  const status = await engineState(page, mode === 'positive');
  if (mode === 'positive') {
    assert(status.text.includes('已就绪') && status.text.includes('支持 fd') && /LGPL/i.test(status.text), 'expected usable LGPL fd-capable engine');
    for (const tool of ['ffmpeg.exe', 'ffprobe.exe']) assert(status.text.toLowerCase().includes(join(root, 'sidecar', 'media-lgpl', tool).toLowerCase()));
  } else {
    assert(status.text.includes('未就绪') && /缺失|未找到/.test(status.text), 'settings must explain missing engine');
  }
  await press(page, closeSettings);
  return { browser, summary, status, ...(mode === 'positive' ? await positive(page) : await negative(page)) };
}
