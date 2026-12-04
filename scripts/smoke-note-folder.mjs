// 职责：用真实 Windows Release 核对备注并发保护与侧栏文件夹回收站。
// 输入：Node 24+、ClipEX.exe、预期 SHA-256、PowerShell、FFmpeg 和 FFprobe 的绝对路径。
// 输出：真实 WebView2 交互、独立 SQLite 和磁盘断言；清理隔离 Job 及系统临时根。
import assert from 'node:assert/strict';
import { createHash, randomUUID } from 'node:crypto';
import { access, copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { runIsolated } from './smoke-step13c-runtime.mjs';

const [exe, sha, launcher, ffmpeg, ffprobe] = process.argv.slice(2);
assert([exe, launcher, ffmpeg, ffprobe].every((path) => path && isAbsolute(path)) && /^[a-f\d]{64}$/i.test(sha),
  'usage: node scripts/smoke-note-folder.mjs <ClipEX.exe> <SHA-256> <powershell.exe> <ffmpeg.exe> <ffprobe.exe>');
const root = join(tmpdir(), `clipex-step11a-${randomUUID()}`); // Existing Job launcher validates this name.
const library = join(root, 'FixtureLibrary');
const folder = 'FolderSmoke';
const files = ['note-a.wav', 'note-b.wav', `${folder}/folder.wav`, `${folder}/Nested/nested.wav`];
const note = 'section[aria-label="备注编辑"]';
const blurNote = (page) => page.eval(() => document.querySelector('#asset-note').blur());
const dialog = 'dialog[data-testid="trash-move-confirm"][open]';
const trashToggle = '[data-testid="folder-trash-toggle"]';
const restoreButton = '[data-testid="trash-restore"]';
const folderRow = `[data-folder-path="${folder}"]`;
const card = (path) => `[data-asset-id][aria-label="${path.split('/').at(-1)}"]`;
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');

function wav(frequency) {
  const samples = 8000;
  const buffer = Buffer.alloc(44 + 2 * samples);
  for (const [offset, label] of [[0, 'RIFF'], [8, 'WAVE'], [12, 'fmt '], [36, 'data']]) buffer.write(label, offset);
  for (const [offset, num] of [[4, buffer.length - 8], [16, 16], [24, samples], [28, 2 * samples], [40, 2 * samples]]) {
    buffer.writeUInt32LE(num, offset);
  }
  for (const [offset, num] of [[20, 1], [22, 1], [32, 2], [34, 16]]) buffer.writeUInt16LE(num, offset);
  for (let i = 0; i < samples; i++) buffer.writeInt16LE(Math.round(8000 * Math.sin(2 * Math.PI * frequency * i / samples)), 44 + 2 * i);
  return buffer;
}

const invoke = (page, command, args = {}) => page.eval((cmd, payload) => window.__TAURI_INTERNALS__.invoke(cmd, payload), command, args);
async function clickPoint(page, label, selector, text) {
  return page.wait(label, (sel, expected) => {
    const item = [...document.querySelectorAll(sel)].find((node) => !node.disabled &&
      (expected === null || node.textContent.trim() === expected));
    if (!item) return false;
    item.scrollIntoView({ block: 'nearest' });
    const { left, top, width, height } = item.getBoundingClientRect();
    const x = left + width / 2, y = top + height / 2;
    return width > 0 && height > 0 && item.contains(document.elementFromPoint(x, y)) && { x, y };
  }, selector, text);
}

async function click(page, label, selector, { text = null, button = 'left' } = {}) {
  const point = await clickPoint(page, label, selector, text);
  // WebView2 may not route CDP mouse input to the renderer. Activate the hit-tested
  // DOM target exactly once, using the real app's event handlers and focus behavior.
  await page.eval(({ x, y }, kind) => {
    const target = document.elementFromPoint(x, y);
    if (kind === 'left') {
      const control = target.closest('button, [data-asset-id]') ?? target;
      control.focus({ preventScroll: true });
      control.click();
    } else target.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 2 }));
  }, point, button);
}

const textClick = (page, scope, text, tag = 'button') => click(page, `button ${text}`, `${scope} ${tag}`, { text });

const readNoteUI = (page) => page.eval((scope) => {
  const section = document.querySelector(scope);
  return { value: section?.querySelector('textarea')?.value, status: section?.querySelector('[role=status]')?.textContent,
    drafts: [...(section?.querySelectorAll('pre') ?? [])].map((node) => node.textContent) };
}, note);

async function selectCard(page, file) {
  const toggle = '[data-testid="toggle-inspector"][aria-expanded="false"]';
  if (await page.eval((sel) => !!document.querySelector(sel), toggle)) await click(page, 'open Inspector', toggle);
  await click(page, `asset ${file}`, `${card(file)} [data-thumb]`);
  await page.wait(`Inspector shows ${file}`, (selector, expected) =>
    document.querySelector(selector)?.hasAttribute('data-selected') &&
    document.querySelector('[data-testid="inspector-filename"] span')?.textContent === expected && !!document.querySelector('#asset-note'),
  card(file), file).catch(async (error) => {
    const state = await page.eval(() => ({ size: [innerWidth, innerHeight],
      selected: [...document.querySelectorAll('[data-asset-id][data-selected]')].map((node) => node.getAttribute('aria-label')),
      inspector: document.querySelector('[data-testid="inspector"]')?.innerText.slice(0, 450),
      expanded: document.querySelector('[data-testid="toggle-inspector"]')?.getAttribute('aria-expanded') }));
    throw new Error(`${error.message}: ${JSON.stringify(state)}`, { cause: error });
  });
}

async function layout(page) {
  const geometry = await page.eval((scope) => {
    const aside = document.querySelector('[data-testid="inspector"]');
    const section = document.querySelector(scope);
    const panel = section.querySelector('pre').parentElement.parentElement.parentElement;
    const scroller = aside.querySelector('.overflow-y-auto');
    panel.scrollIntoView({ block: 'center' });
    const bounds = (node) => node.getBoundingClientRect();
    const within = (inner, outer) => inner.left >= outer.left - 1 && inner.right <= outer.right + 1 &&
      inner.top >= outer.top - 1 && inner.bottom <= outer.bottom + 1;
    const elements = [...panel.querySelectorAll('p, pre, button')].map((node) => {
      const rect = bounds(node);
      const text = document.createRange();
      text.selectNodeContents(node);
      const hit = [0.18, 0.5, 0.82].every((fraction) => node.contains(document.elementFromPoint(
        rect.left + rect.width * fraction, rect.top + rect.height / 2)));
      return { name: node.getAttribute('aria-label') ?? node.textContent,
        width: Math.round(rect.width), height: Math.round(rect.height), visible: hit && within(rect, bounds(scroller)) && within(rect, bounds(aside)),
        textFits: node.scrollWidth <= node.clientWidth + 1 && [...text.getClientRects()].every((line) => within(line, rect)) };
    });
    return { viewport: [innerWidth, innerHeight], inspector: bounds(aside).width, panel: bounds(panel).width, elements };
  }, note);
  assert(geometry.viewport[0] < 1100 && geometry.inspector > 0 && geometry.inspector <= 224, JSON.stringify(geometry));
  assert.equal(geometry.elements.length, 8, JSON.stringify(geometry));
  for (const item of geometry.elements) assert(item.width > 0 && item.height > 0 && item.visible && item.textFits, JSON.stringify(geometry));
  return geometry;
}

async function testNotes(page, db) {
  await selectCard(page, files[0]);
  const id = await page.eval((sel) => document.querySelector(sel).getAttribute('data-asset-id'), card(files[0]));
  const lookup = db.prepare('SELECT body, updated_at FROM notes WHERE asset_id=?');
  const edit = db.prepare('UPDATE notes SET body=?, updated_at=updated_at+1 WHERE asset_id=?');
  const stored = () => ({ ...lookup.get(id) });
  const seed = 'UI 保存的初始备注';
  await page.write('#asset-note', seed);
  await until('initial note saved by real UI', async () => stored().body === seed && (await readNoteUI(page)).status === '已保存');
  const conflict = async (label) => {
    const before = stored();
    const local = `我的现场草稿 ${label}\nLocalDraftWithoutAnySpaces0123456789abcdef`;
    const remote = `并发写入的最新正文 ${label}\nRemoteNoteWithoutAnySpaces9876543210abcdef`;
    await page.eval((scope) => {
      window.noteAcceptance?.observer.disconnect();
      const status = document.querySelector(`${scope} [role=status]`);
      const history = [];
      const observer = new MutationObserver(() => history.push(status.textContent));
      observer.observe(status, { subtree: true, characterData: true, childList: true });
      window.noteAcceptance = { observer, history };
    }, note);
    db.exec('BEGIN IMMEDIATE');
    try {
      await page.write('#asset-note', local);
      const pending = await readNoteUI(page);
      assert.equal(pending.value, local);
      assert.equal(pending.status, '待保存', 'external write must commit before UI save starts');
      assert.equal(edit.run(remote, id).changes, 1);
      db.exec('COMMIT');
    } catch (error) {
      db.exec('ROLLBACK');
      throw error;
    }
    await blurNote(page); // Blur also flushes; no reload or fixture refresh.
    await until(`UI note conflict: ${label}`, async () => (await readNoteUI(page)).status === '冲突 · 自动保存已暂停');
    assert.deepEqual(await readNoteUI(page), { value: local, status: '冲突 · 自动保存已暂停', drafts: [local, remote] });
    const history = await page.eval(() => window.noteAcceptance.history);
    assert(!history.includes('已保存'), JSON.stringify(history));
    assert.equal(await page.eval((scope) => document.querySelector(scope).textContent.includes('两稿均已保留'), note), true);
    assert.deepEqual(stored(), { body: remote, updated_at: before.updated_at + 1 });
    return { local, remote, persisted: stored() };
  };

  const adopt = await conflict('adopt');
  const geometry = await layout(page);
  await selectCard(page, files[1]);
  await delay(650);
  assert.deepEqual(stored(), adopt.persisted, 'switching cards must not write conflicted draft');
  await selectCard(page, files[0]);
  assert.deepEqual(await readNoteUI(page), { value: adopt.local, status: '冲突 · 自动保存已暂停', drafts: [adopt.local, adopt.remote] });
  await textClick(page, note, '采用最新版本');
  await until('adopt remote without writing', async () => {
    const ui = await readNoteUI(page);
    return ui.value === adopt.remote && !ui.status && !ui.drafts.length;
  });
  assert.deepEqual(stored(), adopt.persisted);

  const overwrite = await conflict('overwrite');
  await textClick(page, note, '覆盖为我的草稿');
  await until('explicit overwrite persisted', async () => {
    const ui = await readNoteUI(page);
    return ui.status === '已保存' && ui.value === overwrite.local && !ui.drafts.length && stored().body === overwrite.local;
  });
  assert(stored().updated_at > overwrite.persisted.updated_at);

  const merge = await conflict('merge');
  await textClick(page, note, '合并两稿');
  assert.deepEqual(await readNoteUI(page), { value: `—— 我的草稿 ——\n${merge.local}\n\n—— 最新版本 ——\n${merge.remote}`, status: '待手动保存', drafts: [] });
  const combined = `人工确认：\n${merge.local}\n${merge.remote}`;
  await page.write('#asset-note', combined);
  await blurNote(page);
  await delay(650);
  assert.deepEqual(stored(), merge.persisted, 'merged edits must not auto-save or flush on blur');
  await textClick(page, note, '保存草稿');
  await until('manual merge persisted', async () => {
    const ui = await readNoteUI(page);
    return ui.status === '已保存' && ui.value === combined && !ui.drafts.length && stored().body === combined;
  });
  assert(stored().updated_at > merge.persisted.updated_at);
  return { conflictCount: 3, geometry, switchPreservedBoth: true, adoptedWithoutWrite: true, overwritten: true, mergedManually: true };
}

async function testTrash(page, db, checksums) {
  const subjects = files.slice(2);
  const expectFiles = async (base) => {
    for (const file of subjects) assert.equal(hash(await readFile(join(base, file.slice(folder.length + 1)))), checksums[file]);
  };
  const query = db.prepare('SELECT asset_id, rel_path FROM locations WHERE file_name IN (?, ?) ORDER BY file_name');
  const locations = () => query.all(...subjects.map((path) => path.split('/').at(-1))).map((row) => ({ ...row }));
  const before = locations();
  assert.deepEqual(before.map((row) => row.rel_path.replaceAll('\\', '/')), subjects);
  const openConfirm = async () => {
    await click(page, 'folder context target', `${folderRow} [data-folder-select]`, { button: 'right' });
    await textClick(page, '[data-folder-popup]', '移入回收站', '[role="menuitem"]');
    const message = await page.wait('folder confirmation', (sel) => document.querySelector(sel)?.innerText, dialog);
    assert(message.includes(folder) && message.includes('2 项素材'), message);
    assert.deepEqual(await invoke(page, 'list_trash'), []);
    await expectFiles(join(library, folder));
  };
  await click(page, 'select fixture folder', `${folderRow} [data-folder-select]`);
  await page.wait('folder selected', (sel) => !!document.querySelector(`${sel}[data-folder-current]`), folderRow);
  await openConfirm();
  await textClick(page, dialog, '取消');
  await page.wait('cancel closes modal', (sel) => !document.querySelector(sel), dialog);
  assert.deepEqual(await invoke(page, 'list_trash'), []);
  assert.deepEqual(locations(), before);
  await expectFiles(join(library, folder));

  await openConfirm();
  await click(page, 'confirm folder trash', `${dialog} [data-testid="trash-move-confirm-action"]`);
  const entries = await until('one folder in trash', async () => {
    const rows = await invoke(page, 'list_trash');
    return rows.length === 1 && rows;
  });
  const [entry] = entries;
  assert.deepEqual([entry.kind, entry.original_rel_path, entry.asset_count], ['folder', folder, subjects.length]);
  assert.match(entry.trash_id, /^[\da-f-]{36}$/i);
  await assert.rejects(access(join(library, folder)), { code: 'ENOENT' });
  const vault = join(library, '.clipex_trash', entry.trash_id);
  await expectFiles(join(vault, 'payload'));
  assert(locations().every((row, i) => row.asset_id === before[i].asset_id && row.rel_path.startsWith('.clipex_trash')));
  await page.wait('trashed folder hidden from sidebar', (sel) => !document.querySelector(sel), folderRow);
  await click(page, 'toggle recycle bin', trashToggle);
  await page.wait('folder entry shown in trash UI', (sel, name) => document.querySelector(sel)?.getAttribute('aria-label') === `恢复 ${name}`,
    restoreButton, folder);
  await click(page, 'restore fixture folder', restoreButton);
  await page.wait('empty trash after restore', () => document.querySelector('[data-testid="trash-view"]')?.innerText.includes('回收站为空'));
  assert.deepEqual(await invoke(page, 'list_trash'), []);
  await expectFiles(join(library, folder));
  await assert.rejects(access(vault), { code: 'ENOENT' });
  assert.deepEqual(locations(), before);
  await click(page, 'toggle recycle bin', trashToggle);
  await click(page, 'select fixture folder', `${folderRow} [data-folder-select]`);
  await page.wait('restored folder asset in browser', (sel) => !!document.querySelector(sel), card(subjects[0]));
  return { cancelledWithoutChange: true, originalsMovedWithIdenticalBytes: subjects.length, restoredBytesAndIds: subjects.length };
}

assert.equal(hash(await readFile(exe)), sha.toLowerCase());
await mkdir(root);
try {
  await mkdir(join(library, folder, 'Nested'), { recursive: true });
  const staged = join(root, 'ClipEX.exe');
  await copyFile(exe, staged);
  assert.equal(hash(await readFile(staged)), sha.toLowerCase());
  const checksums = {};
  for (const [i, file] of files.entries()) {
    const bytes = wav(300 + 100 * i);
    checksums[file] = hash(bytes);
    await writeFile(join(library, file), bytes, { flag: 'wx' });
  }
  const result = await runIsolated({ root, launcher, hash: sha, ffmpeg, ffprobe }, async (page) => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: 980, height: 720, deviceScaleFactor: 1, mobile: false });
    await page.wait('Tauri IPC initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
    assert.deepEqual(await invoke(page, 'list_roots'), [], 'Isolation did not open an empty database');
    const settings = await invoke(page, 'get_settings');
    const updated = await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
    assert.equal(updated.close_to_tray, false, 'isolated app must exit instead of minimizing to tray');
    const { root_id: rootId } = await invoke(page, 'add_root', { path: library });
    const scan = await invoke(page, 'scan_root', { rootId, forceRehash: false });
    assert(scan.complete && scan.indexed === files.length, 'synthetic WAV index incomplete');
    await page.send('Page.reload'); // Fixture setup only: load the new root into the real UI.
    await page.wait('mounted library and app diagnostics ready', (sel) => !!document.querySelector(sel) && !!window.__clipexStep13cFaults, card(files[0]));
    const db = new DatabaseSync(join(root, 'data', 'library.db'), { enableForeignKeyConstraints: true, timeout: 5000 });
    try {
      const notes = await testNotes(page, db);
      console.log('note_conflict_checks=passed');
      const trash = await testTrash(page, db, checksums);
      return { notes, trash };
    } finally { db.close(); }
  });
  console.log(JSON.stringify({ releaseSha256: sha.toLowerCase(), ...result }));
} finally {
  assert.equal(join(tmpdir(), root.split(/[\\/]/).at(-1)), root);
  assert.match(root.split(/[\\/]/).at(-1), /^clipex-step11a-[\da-f-]{36}$/);
  await rm(root, { recursive: true, force: true, maxRetries: 12, retryDelay: 200 });
  await assert.rejects(access(root), { code: 'ENOENT' });
  assert.equal(hash(await readFile(exe)), sha.toLowerCase());
  console.log('temp_root_removed=true release_sha256_unchanged=true');
}
