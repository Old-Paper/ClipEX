// 职责：用真实 Windows Release 验证外部文件变更自动同步到素材卡与已选检查器。
// 输入：Node 24+、ClipEX.exe、预期 SHA-256、PowerShell、FFmpeg、FFprobe 的绝对路径。
// 输出：外部新增、同路径替换、改名与删除的 DOM/只读 SQLite 证据；清理隔离 Job 及临时根。
import assert from 'node:assert/strict';
import { createHash, randomUUID } from 'node:crypto';
import { access, copyFile, mkdir, readFile, realpath, rename, rm, unlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, join, normalize } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { until } from './smoke-step12d-cdp.mjs';
import { runIsolated } from './smoke-step13c-runtime.mjs';

const [exe, sha, launcher, ffmpeg, ffprobe] = process.argv.slice(2);
assert(process.platform === 'win32' && [exe, launcher, ffmpeg, ffprobe].every((path) => path && isAbsolute(path)) &&
  /^[a-f\d]{64}$/i.test(sha),
'usage (Windows): node scripts/smoke-live-watch.mjs <ClipEX.exe> <SHA-256> <powershell.exe> <ffmpeg.exe> <ffprobe.exe>');
const root = join(tmpdir(), `clipex-step11a-${randomUUID()}`); // Existing Job launcher validates this name.
const anchorName = 'watch-anchor.wav';
const addedName = 'watch-added.wav';
const renamedName = 'watch-renamed.wav';
const uuid = /^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i;
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');
const absent = (path) => assert.rejects(access(path), { code: 'ENOENT' });
const invoke = (page, command, args = {}) => page.eval((cmd, payload) => window.__TAURI_INTERNALS__.invoke(cmd, payload), command, args);

function wav(seconds, frequency) {
  const sampleRate = 8000;
  const samples = seconds * sampleRate;
  const bytes = Buffer.alloc(44 + 2 * samples);
  for (const [offset, label] of [[0, 'RIFF'], [8, 'WAVE'], [12, 'fmt '], [36, 'data']]) bytes.write(label, offset);
  for (const [offset, number] of [[4, bytes.length - 8], [16, 16], [24, sampleRate], [28, 2 * sampleRate], [40, 2 * samples]]) {
    bytes.writeUInt32LE(number, offset);
  }
  for (const [offset, number] of [[20, 1], [22, 1], [32, 2], [34, 16]]) bytes.writeUInt16LE(number, offset);
  for (let i = 0; i < samples; i++) {
    bytes.writeInt16LE(Math.round(8000 * Math.sin(2 * Math.PI * frequency * i / sampleRate)), 44 + 2 * i);
  }
  return bytes;
}

function fixture(seconds, frequency, sizeText) {
  const bytes = wav(seconds, frequency);
  // These fixtures are smaller than fp1's sampling threshold, so the whole file is included.
  const size = Buffer.alloc(8);
  size.writeBigUInt64LE(BigInt(bytes.length));
  const fingerprint = `fp1:${createHash('sha256').update('ClipEX-fp1').update(size).update(bytes).digest('hex')}`;
  return { bytes, fingerprint, sizeText, durationMs: seconds * 1000, durationText: `0:0${seconds}` };
}

const anchor = fixture(2, 220, '31.29 KB');
const original = fixture(1, 440, '15.67 KB');
const replacement = fixture(3, 660, '46.92 KB');

async function clickOnCard(page, name) {
  const selector = `[data-asset-id][aria-label="${name}"]`;
  // As in the other Release smoke, activate the hit-tested control once. Native WebView2
  // does not consistently route CDP mouse input to the renderer.
  await page.wait(`click visible card ${name}`, (sel) => {
    const card = document.querySelector(sel);
    const thumb = card?.querySelector('[data-thumb]');
    if (!thumb || card.closest('[inert]')) return false;
    thumb.scrollIntoView({ block: 'nearest' });
    const { left, top, width, height } = thumb.getBoundingClientRect();
    const target = document.elementFromPoint(left + width / 2, top + height / 2);
    if (!width || !height || !thumb.contains(target)) return false;
    card.click();
    return true;
  }, selector);
}

async function observeErrors(page) {
  await page.eval(() => {
    const faults = new Set();
    const selector = '[role="alert"], [role="status"].text-red-200, [data-testid="inspector-specs"] > [role="status"]';
    const capture = () => {
      for (const node of document.querySelectorAll(selector)) {
        if (node.getClientRects().length && node.textContent.trim()) faults.add(node.textContent.trim());
      }
      const inspector = document.querySelector('[data-testid="inspector"]');
      if (inspector?.innerText.includes('备注和标签暂不可用')) faults.add('备注和标签暂不可用');
    };
    const observer = new MutationObserver(capture);
    observer.observe(document.body, { childList: true, characterData: true, attributes: true, subtree: true });
    Object.defineProperty(window, '__clipexLiveWatchFaults', { value: faults });
    capture();
  });
}

const readUi = (page) => page.eval(() => {
  const inspector = document.querySelector('[data-testid="inspector"]');
  const specs = inspector?.querySelector('[data-testid="inspector-specs"]');
  const field = (name) => specs?.querySelector(`[data-spec="${name}"] dd`)?.textContent ?? null;
  const cards = [...document.querySelectorAll('[data-asset-id]')].sort((a, b) => a.ariaLabel.localeCompare(b.ariaLabel));
  return {
    cards: cards.map((node) => ({ id: node.dataset.assetId, name: node.ariaLabel, selected: node.hasAttribute('data-selected'),
      caption: node.querySelector('[data-asset-name]')?.textContent ?? null,
      secondary: node.querySelector('[data-asset-name] + span')?.textContent ?? null })),
    inspector: {
      visible: !!inspector?.getClientRects().length,
      empty: inspector?.innerText.includes('选择素材以查看详情') ?? false,
      name: inspector?.querySelector('[data-testid="inspector-filename"] span')?.textContent ?? null,
      path: inspector?.querySelector('[data-testid="copy-file-path"]')?.getAttribute('title') ?? null,
      state: specs?.dataset.state ?? null,
      format: field('format'), size: field('file-size'), duration: field('duration'),
      noteReady: !!inspector?.querySelector('#asset-note'),
    },
    faults: window.__clipexLiveWatchFaults ? [...window.__clipexLiveWatchFaults] : null,
  };
});

function expectRow(row, name, fixtureData, id, missing = 0) {
  assert(row, `missing SQLite row for ${name}`);
  assert.match(row.id, uuid);
  assert.equal(row.id, id ?? row.id, `${name}: SQLite asset identity`);
  assert.deepEqual([row.name, row.path, row.missing, row.size, row.fingerprint, row.durationMs],
    [name, name, missing, fixtureData.bytes.length, fixtureData.fingerprint, fixtureData.durationMs], `${name}: SQLite row`);
}

function expectCard(card, name, fixtureData, id, selected) {
  assert.deepEqual(card, { id, name, selected, caption: name, secondary: `${fixtureData.durationText} · ${fixtureData.sizeText}` });
}

function expectInspector(inspector, expectedPath, fixtureData) {
  if (!expectedPath) {
    assert.deepEqual(inspector, { visible: true, empty: true, name: null, path: null,
      state: null, format: null, size: null, duration: null, noteReady: false });
    return;
  }
  assert.deepEqual({ ...inspector, path: normalize(inspector.path ?? '').toLowerCase() }, {
    visible: true, empty: false, name: basename(expectedPath), path: normalize(expectedPath).toLowerCase(),
    state: 'ready', format: 'WAV', size: fixtureData.sizeText, duration: fixtureData.durationText, noteReady: true,
  });
}

async function exerciseWatch(page, db, library, rootId) {
  const query = db.prepare(`SELECT asset_id AS id, file_name AS name, rel_path AS path, missing,
    size_bytes AS size, fingerprint, duration_ms AS durationMs
    FROM locations JOIN assets USING(asset_id) LEFT JOIN media_meta USING(asset_id)
    WHERE root_id=? ORDER BY file_name`);
  const results = [];
  let anchorId, assetId;
  async function converge(stage, started, { name, fixtureData, selected = false, missing = false } = {}) {
    return until(`live watcher: ${stage}`, async () => {
      const ui = await readUi(page);
      const rows = query.all(rootId).map((row) => ({ ...row }));
      assert.deepEqual(ui.faults, [], 'unexpected UI message or WebView navigation');
      assert.equal(rows.length, name ? 2 : 1, `SQLite rows: ${JSON.stringify(rows)}`);
      const stable = rows.find((row) => row.name === anchorName);
      expectRow(stable, anchorName, anchor, anchorId);
      assert.equal(ui.cards.length, name && !missing ? 2 : 1, `DOM cards: ${JSON.stringify(ui.cards)}`);
      expectCard(ui.cards.find((card) => card.name === anchorName), anchorName, anchor, stable.id, false);
      const subject = name ? rows.find((row) => row.name === name) : null;
      if (name) {
        expectRow(subject, name, fixtureData, assetId, Number(missing));
        assert.notEqual(subject.id, stable.id);
        if (!missing) expectCard(ui.cards.find((card) => card.name === name), name, fixtureData, subject.id, selected);
      }
      expectInspector(ui.inspector, selected ? join(library, name) : null, fixtureData);
      const evidence = { stage, elapsedMs: Math.round(performance.now() - started), cards: ui.cards, inspector: ui.inspector, rows };
      results.push(evidence);
      console.log(JSON.stringify(evidence));
      return { anchorId: stable.id, assetId: subject?.id };
    }, 20000);
  }

  await observeErrors(page);
  ({ anchorId } = await converge('baseline', performance.now()));
  const added = join(library, addedName);
  const renamed = join(library, renamedName);
  await absent(added);
  await absent(renamed);

  // Beyond this point no reload, scan, refresh IPC, event injection, or navigation.
  let started = performance.now();
  await writeFile(added, original.bytes, { flag: 'wx' });
  ({ assetId } = await converge('external-add', started, { name: addedName, fixtureData: original }));
  await clickOnCard(page, addedName);
  await converge('selected-before-change', performance.now(), { name: addedName, fixtureData: original, selected: true });

  // Stage outside the watched library, then replace its path in one Windows rename.
  const stagedReplacement = join(root, 'replacement-source.wav');
  await writeFile(stagedReplacement, replacement.bytes, { flag: 'wx' });
  started = performance.now();
  await rename(stagedReplacement, added);
  assert.deepEqual(await readFile(added), replacement.bytes);
  await converge('same-path-replace', started, { name: addedName, fixtureData: replacement, selected: true });

  started = performance.now();
  await rename(added, renamed);
  await absent(added);
  assert.deepEqual(await readFile(renamed), replacement.bytes);
  await converge('external-rename', started, { name: renamedName, fixtureData: replacement, selected: true });

  started = performance.now();
  await unlink(renamed);
  await absent(renamed);
  await converge('external-delete', started, { name: renamedName, fixtureData: replacement, missing: true });
  assert.deepEqual(await readFile(join(library, anchorName)), anchor.bytes);
  return { preservedAssetId: assetId, scenarios: results.map(({ stage, elapsedMs }) => ({ stage, elapsedMs })) };
}

assert.equal(hash(await readFile(exe)), sha.toLowerCase(), 'Release hash mismatch');
await mkdir(root);
try {
  const fixturePath = join(root, 'FixtureLibrary');
  await mkdir(fixturePath);
  const library = await realpath(fixturePath);
  const staged = join(root, 'ClipEX.exe');
  await copyFile(exe, staged);
  assert.equal(hash(await readFile(staged)), sha.toLowerCase(), 'copied Release hash mismatch');
  await writeFile(join(library, anchorName), anchor.bytes, { flag: 'wx' });
  const result = await runIsolated({ root, launcher, hash: sha, ffmpeg, ffprobe }, async (page) => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: 980, height: 720, deviceScaleFactor: 1, mobile: false });
    await page.wait('Tauri IPC initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
    assert.deepEqual(await invoke(page, 'list_roots'), [], 'Isolation did not open an empty database');
    const settings = await invoke(page, 'get_settings');
    const updated = await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
    assert.equal(updated.close_to_tray, false, 'isolated app must exit instead of minimizing to tray');
    const { root_id: rootId } = await invoke(page, 'add_root', { path: library });
    const scan = await invoke(page, 'scan_root', { rootId, forceRehash: false });
    assert(scan.complete && scan.indexed === 1, 'initial fixture scan incomplete');
    await page.send('Page.reload'); // Fixture setup only: load the newly mounted root into the UI.
    await page.wait('mounted fixture and app diagnostics', (name) => !!window.__clipexStep13cFaults &&
      !!document.querySelector(`[data-asset-id][aria-label="${name}"]`), anchorName);
    const db = new DatabaseSync(join(root, 'data', 'library.db'), { readOnly: true, timeout: 5000 });
    try { return await exerciseWatch(page, db, library, rootId); }
    finally { db.close(); }
  });
  console.log(JSON.stringify({ releaseSha256: sha.toLowerCase(), ...result }));
} finally {
  assert.equal(dirname(root), normalize(tmpdir()));
  assert(basename(root).startsWith('clipex-step11a-') && uuid.test(basename(root).slice('clipex-step11a-'.length)));
  await rm(root, { recursive: true, force: true, maxRetries: 12, retryDelay: 200 });
  await absent(root);
  assert.equal(hash(await readFile(exe)), sha.toLowerCase(), 'original Release changed during smoke');
  console.log('temp_root_removed=true release_sha256_unchanged=true');
}
