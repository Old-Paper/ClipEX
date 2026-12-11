// 职责：用真实 Windows Release、合成媒体与隔离 WebView2 复验版权标识和持久化。
// 输入：已验哈希的 TEMP 副本、Windows PowerShell、FFmpeg/FFprobe 与可选截图路径。
// 输出：原件完整性、真实预览产物、交互及 SQLite 证据，两轮进程归零。
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createHash } from 'node:crypto';
import { lstat, mkdir, readdir, readFile, realpath, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, join, normalize, relative, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { promisify } from 'node:util';
import { until } from './smoke-step12d-cdp.mjs';
import { runIsolated } from './smoke-step13c-runtime.mjs';
import { activateLibrary, assertCards, exercise, exerciseAutomatic, filters, inspect } from './copyright-badge-live-ui.mjs';

const [root, launcher, hash, ffmpeg, ffprobe, screenshot] = process.argv.slice(2);
const uuid = /^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i;
const samePath = (a, b) => normalize(a).toLowerCase() === normalize(b).toLowerCase();
assert(process.platform === 'win32' && Number(process.versions.node.split('.')[0]) >= 24);
assert([root, launcher, ffmpeg, ffprobe].every(path => path && isAbsolute(path)) && /^[a-f\d]{64}$/i.test(hash));
assert.equal(resolve(root), root);
assert(samePath(dirname(root), tmpdir()) && /^clipex-step11a-/.test(basename(root)) && uuid.test(basename(root).slice(15)),
  'Use the guarded PowerShell launcher and a unique fixture root under TEMP.');
assert(!screenshot || (isAbsolute(screenshot) && resolve(screenshot) === screenshot && samePath(dirname(screenshot), tmpdir()) &&
  /^clipex-copyright-[a-z0-9-]+\.png$/.test(basename(screenshot))), 'Screenshot must stay under TEMP.');
assert.deepEqual(await readdir(root), ['ClipEX.exe'], 'Fixture directory must initially contain only the checked Release copy.');
const staged = join(root, 'ClipEX.exe');
const exeStat = await lstat(staged);
assert(exeStat.isFile() && !exeStat.isSymbolicLink());
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
assert.equal(sha(await readFile(staged)), hash.toLowerCase());

const libraryPath = join(root, 'FixtureLibrary');
await mkdir(libraryPath);
const library = await realpath(libraryPath);
const data = join(root, 'data');
const thumbs = join(data, 'thumbs');
const invoke = (page, command, args = {}) => page.eval((name, payload) => window.__TAURI_INTERNALS__.invoke(name, payload), command, args);
const run = promisify(execFile);
const media = [
  { name: 'tone-330.wav', kind: 'audio', lavfi: 'sine=frequency=330:sample_rate=48000', encoding: ['-t', '4', '-af', 'volume=0.25,afade=t=in:st=0:d=4', '-c:a', 'pcm_s16le'] },
  { name: 'tone-660.wav', kind: 'audio', lavfi: 'sine=frequency=660:sample_rate=48000', encoding: ['-t', '5', '-af', 'volume=0.25,afade=t=out:st=0:d=5', '-c:a', 'pcm_s16le'] },
  { name: 'motion-bars.mp4', kind: 'video', lavfi: 'testsrc2=size=320x180:rate=24', encoding: ['-t', '4', '-c:v', 'libx264', '-pix_fmt', 'yuv420p'] },
  { name: 'motion-rgb.mp4', kind: 'video', lavfi: 'smptebars=size=320x180:rate=24', encoding: ['-t', '5', '-c:v', 'libx264', '-pix_fmt', 'yuv420p'] },
  { name: 'reference.png', kind: 'image', lavfi: 'testsrc2=size=160x90:rate=1', encoding: ['-frames:v', '1', '-threads', '1', '-update', '1'] },
];
const evidenceNote = 'Copyright desktop fixture note';

async function makeMedia() {
  const source = {};
  for (const { name, kind, lavfi, encoding } of media) {
    const path = join(library, name);
    const options = { cwd: root, windowsHide: true, timeout: 15000 };
    await run(ffmpeg, ['-nostdin', '-hide_banner', '-loglevel', 'error', '-n', '-f', 'lavfi', '-i', lavfi, '-map_metadata', '-1', ...encoding, path], options);
    const { stdout } = await run(ffprobe, ['-v', 'error', '-show_entries', 'stream=codec_name,codec_type,width,height,duration,sample_rate', '-of', 'json', path], options);
    const [stream, ...other] = JSON.parse(stdout).streams;
    const expectedCodec = { audio: 'pcm_s16le', video: 'h264', image: 'png' }[kind];
    assert.equal(stream.codec_name, expectedCodec);
    assert.equal(stream.codec_type, kind === 'image' ? 'video' : kind);
    assert.deepEqual(other, []);
    if (kind !== 'image') assert(Number(stream.duration) >= 4);
    const bytes = await readFile(path);
    source[name] = { kind, ...stream, bytes: bytes.length, sha256: sha(bytes) };
  }
  assert.equal(new Set(Object.values(source).map(({ sha256 }) => sha256)).size, media.length);
  return source;
}

async function derivativePixels(kind, original, cached) {
  const options = { cwd: root, windowsHide: true, timeout: 12000, encoding: 'buffer', maxBuffer: 512 * 1024 };
  const decode = async (path, vf = []) => (await run(ffmpeg, ['-nostdin', '-hide_banner', '-loglevel', 'error',
    '-filter_threads', '1', '-threads', '1', '-i', path, ...vf, '-frames:v', '1', '-pix_fmt', 'rgb24', '-f', 'rawvideo', '-'], options)).stdout;
  const pixels = await decode(cached);
  if (kind === 'video') {
    const first = await decode(original, ['-vf', "scale=w='max(1,round(iw*min(1,320/max(iw,ih))))':h='max(1,round(ih*min(1,320/max(iw,ih))))'"]);
    assert.equal(pixels.length, 320 * 180 * 3);
    assert.equal(sha(pixels), sha(first), 'Cached WebP pixels differ from the independently decoded FFmpeg first frame');
    return { firstFrameRgbSha256: sha(first) };
  }
  if (kind === 'audio') {
    assert.equal(pixels.length, 320 * 180 * 3);
    let bluePixels = 0;
    for (let i = 0; i < pixels.length; i += 3) {
      if (pixels[i] === 0x38 && pixels[i + 1] === 0xbd && pixels[i + 2] === 0xf8) bluePixels++;
    }
    assert(bluePixels > 320, 'Expected a visible cyan waveform, beyond a flat single row');
    return { waveformCyanPixels: bluePixels };
  }
  assert.equal(pixels.length, 160 * 90 * 3);
  return { imageRgbSha256: sha(pixels) };
}

async function fixture(page) {
  const { thumbs_root_dir: cache } = await invoke(page, 'runtime_paths');
  assert(samePath(cache, thumbs), `Expected only the isolated thumbnail cache, got ${cache}`);
  assert.deepEqual(await invoke(page, 'list_roots'), [], 'Expected a fresh isolated DB');
  const settings = await invoke(page, 'get_settings');
  const updated = await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  assert.equal(updated.close_to_tray, false);
  const { root_id: rootId } = await invoke(page, 'add_root', { path: library });
  assert.match(rootId, uuid);
  const scan = await invoke(page, 'scan_root', { rootId, forceRehash: false });
  assert(scan.complete && scan.indexed === media.length, `Unexpected scan report: ${JSON.stringify(scan)}`);
  const rows = await until('all actual derivative caches completed', async () => {
    const { items, total } = await invoke(page, 'list_asset_cards', { query: { root_id: rootId, media_type: null, offset: 0, limit: 10 } });
    assert.equal(total, media.length);
    for (const { name, kind } of media) {
      const row = items.find(item => item.file_name === name);
      assert.equal(row?.media_type, kind);
      assert.match(row.asset_id, uuid);
      if (row.thumb_status !== 'ready' || !row.thumb_rel_path || (kind !== 'image' && !row.duration_ms)) return false;
    }
    return items;
  }, 45000);
  const assets = Object.fromEntries(rows.map(row => [row.file_name, row.asset_id]));
  const thumbnails = {};
  for (const row of rows) {
    const path = resolve(thumbs, row.thumb_rel_path);
    const underCache = relative(thumbs, path);
    assert(underCache && !underCache.startsWith('..') && !isAbsolute(underCache));
    const bytes = await readFile(path);
    assert.equal(bytes.toString('ascii', 0, 4), 'RIFF');
    assert.equal(bytes.toString('ascii', 8, 12), 'WEBP');
    assert(bytes.length > 100, 'Expected nontrivial cached pixels');
    const pixels = await derivativePixels(row.media_type, join(library, row.file_name), path);
    thumbnails[row.file_name] = { durationMs: row.duration_ms, webpBytes: bytes.length, sha256: sha(bytes), ...pixels };
  }
  assert.equal(new Set(Object.values(thumbnails).map(({ sha256 }) => sha256)).size, media.length);
  for (const { name, kind } of media) {
    if (kind === 'image') continue;
    const assetId = assets[name];
    const rating = await invoke(page, 'edit_assets_recorded', { assetIds: [assetId], change: { field: 'rating', rating: 4 } });
    assert.equal(rating[0]?.after?.value, 4);
    const note = await invoke(page, 'upsert_note', { assetId, body: evidenceNote, expectedUpdatedAt: null });
    assert.equal(note.status, 'saved');
  }
  // Window state is refreshed once after fixture setup. All copyright changes go through the rendered controls.
  await page.send('Page.reload');
  await activateLibrary(page, rootId);
  await assertCards(page, Object.fromEntries(rows.map(row => [row.file_name, null])));
  return { rootId, assets, thumbnails };
}

function readDatabase(rootId, assets, expected, rightNames = []) {
  const db = new DatabaseSync(join(data, 'library.db'), { readOnly: true, timeout: 5000 });
  try {
    const rows = db.prepare(`SELECT l.file_name AS name, a.asset_id AS id, a.copyright_status AS status,
      a.rating, n.body AS note, r.asset_id AS authorization FROM locations l
      JOIN assets a USING(asset_id) LEFT JOIN notes n USING(asset_id) LEFT JOIN asset_rights r USING(asset_id)
      WHERE l.root_id=? AND l.missing=0 ORDER BY l.file_name`).all(rootId).map(row => ({ ...row }));
    assert.deepEqual(Object.fromEntries(rows.map(({ name, id }) => [name, id])), assets);
    assert.deepEqual(Object.fromEntries(rows.map(({ name, status }) => [name, status])), expected);
    for (const { name, rating, note, authorization } of rows) {
      const image = media.find(row => row.name === name).kind === 'image';
      assert.deepEqual([rating, note, authorization], image ? [0, null, null] : [4, evidenceNote, rightNames.includes(name) ? assets[name] : null]);
    }
    return rows;
  } finally { db.close(); }
}

const source = await makeMedia();
const context = { root, launcher, hash, ffmpeg, ffprobe };
const automaticNames = ["tone-660.wav", "motion-rgb.mp4"];
let setup, expected, manual;
let lastPage;
async function launch(task) {
  try {
    return await runIsolated(context, async (page, transport) => {
      lastPage = page;
      await page.send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false });
      const result = await task(page, transport);
      assert.deepEqual(page.faults, [], 'Real WebView2 reported warnings, exceptions, or CSP issues');
      return result;
    });
  } catch (error) {
    if (lastPage?.faults.length) console.error(`copyright_webview_faults=${JSON.stringify(lastPage.faults).slice(0, 4000)}`);
    throw error;
  }
}

const first = await launch(async page => {
  setup = await fixture(page);
  const result = await exercise(page);
  const sqlite = readDatabase(setup.rootId, setup.assets, result.expected);
  expected = await exerciseAutomatic(page, result.expected, setup.assets, request => invoke(page, 'save_asset_rights', { request }));
  manual = { ...result.expected, 'motion-rgb.mp4': null };
  const automaticSqlite = readDatabase(setup.rootId, setup.assets, manual, automaticNames);
  const { data: base64 } = await page.send('Page.captureScreenshot', { format: 'png', fromSurface: true });
  const png = Buffer.from(base64, 'base64');
  assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [1200, 800]);
  if (screenshot) await writeFile(screenshot, png, { flag: 'wx' });
  return { ...result, sqlite, automatic: expected, automaticSqlite, screenshot: { path: screenshot ?? null, bytes: png.length, sha256: sha(png) } };
});
console.log(`copyright_first_launch=${JSON.stringify(first)}`);
const second = await launch(async page => {
  const roots = await invoke(page, 'list_roots');
  assert.equal(roots.length, 1);
  assert.equal(roots[0].root_id, setup.rootId);
  await activateLibrary(page, setup.rootId);
  const cards = await assertCards(page, expected);
  assert.deepEqual(Object.fromEntries(cards.map(({ name, id }) => [name, id])), setup.assets);
  await inspect(page, 'tone-330.wav', expected['tone-330.wav']);
  return { persisted: cards, filters: await filters(page, expected), sqlite: readDatabase(setup.rootId, setup.assets, manual, automaticNames) };
});
assert.notEqual(second.appPid, first.appPid, 'Expected a fresh ClipEX process after complete exit');
assert.notEqual(second.browserPid, first.browserPid, 'Expected a fresh WebView2 browser process after complete exit');
for (const [name, { sha256 }] of Object.entries(source)) assert.equal(sha(await readFile(join(library, name))), sha256);
console.log(`copyright_relaunch=${JSON.stringify(second)}`);
console.log(`copyright_media=${JSON.stringify({ source, thumbnails: setup.thumbnails, originalBytesUnchanged: true })}`);