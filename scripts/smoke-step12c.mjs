// 职责：用真实 WebView2 输入检验双区标签、库内元数据隔离、跨库搜索及重启。
// 输入：归属已校验的回环 CDP 端口、隔离运行阶段及位于系统 TEMP 的测试根。
// 输出：工作区断言与逐类 CDP 诊断，不访问真实用户库、剪贴板或外部站点。
import assert from 'node:assert/strict';
import { lstat, mkdir, readFile, realpath, writeFile } from 'node:fs/promises';
import { basename, dirname, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { card, center, connect, until } from './smoke-step12a-cdp.mjs';

const [, , port, phase] = process.argv;
assert(/^\d+$/.test(port) && +port > 0 && +port <= 65535 && ['primary', 'restart'].includes(phase),
  'Run via smoke-step12c.ps1');
const requestedRoot = process.env.CLIPEX_MEDIA_SMOKE_ROOT;
const root = await realpath(requestedRoot);
assert.equal(resolve(requestedRoot).toLowerCase(), root.toLowerCase());
assert.equal(dirname(root).toLowerCase(), (await realpath(process.env.TEMP)).toLowerCase());
assert.match(basename(root), /^clipex-step11a-[a-f0-9-]+$/i);

// Distinct deterministic 64×48 RGB PNGs; no network, generated subprocesses, or shared byte fingerprints.
const fixtures = [
  ['PaperLib', 'PaperScenes', 'step12c-synthetic-a.png', 'iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAZElEQVR4nO3PUQkAIBTAwBfNBEY3kyH8OITBAtzmrP11wwUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY8dgHw0lDxe2BsdgAAAABJRU5ErkJggg=='],
  ['SfxLib', 'Effects', 'step12c-synthetic-b.png', 'iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAZElEQVR4nO3PUQkAIBTAwFfDopaznCH8OITBAtxm7fN1wwUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY8dgEzBHjijc9jSAAAAABJRU5ErkJggg=='],
];
const [A, B] = fixtures.map(([label, folder, file, png]) => ({ label, folder, file, png, path: resolve(root, label) }));
const sharedSearch = 'step12c-synthetic';
const note = '合成备注：朱红符号镜头（仅 A）';
const tag = '高能转场';
const sourceId = 'step12c-synthetic-root-a';
const sourceUrl = 'https://example.invalid/clipex/step12c/a';

for (const fixture of [A, B]) {
  assert((await lstat(fixture.path)).isDirectory(), 'Fixture library must not be a link');
  assert.equal((await realpath(fixture.path)).toLowerCase(), fixture.path.toLowerCase());
  const subdir = resolve(fixture.path, fixture.folder);
  if (phase === 'primary') {
    await mkdir(subdir);
    await writeFile(resolve(subdir, fixture.file), Buffer.from(fixture.png, 'base64'), { flag: 'wx' });
  }
}

const cdp = await connect(port, () => {});
const { click, evaluate, key } = cdp;
const byId = (id) => `[data-testid="${id}"]`;
const rights = (name) => byId(`rights-${name}`);
const inspectorName = byId('inspector-filename');
const noteBox = '#asset-note';
const searchBox = 'input[aria-label="搜索文件名、标签、备注和本地 AI 摘要"]';
const crossButton = '[data-workspace-cross-search]';
const onlineButton = '[data-workspace-online]';
const onlinePanel = '[data-workspace-online-viewport]';
const tabButton = '[data-workspace-root]';
const tagButton = `[data-tag-prefix="${tag}"]`;
const tagInput = 'section[aria-label="标签编辑"] input[aria-label="添加标签"]';
const tagChip = `section[aria-label="标签编辑"] button[aria-label="移除标签 ${tag}"]`;
const value = (selector) => evaluate((query) => document.querySelector(query)?.value ?? null, selector);
const text = (selector) => evaluate((query) => document.querySelector(query)?.textContent.trim() ?? '', selector);
const pressed = (selector) => evaluate((query) => document.querySelector(query)?.getAttribute('aria-pressed'), selector);
const shown = (selector) => evaluate((query) => document.querySelector(query)?.checkVisibility() ?? false, selector);
const clickSelector = async (selector) => click(await until(`hittable ${selector}`, () => evaluate(center, selector, true)));
const activeTab = () => text(`${tabButton}[aria-pressed="true"]`);
const waitActive = (fixture) => until(`${fixture.label} tab active`, async () => await activeTab() === fixture.label);
const sidebar = (fixture) => until(`sidebar isolated to ${fixture.label}/${fixture.folder}`, () => evaluate((tab, label, folder) => {
  const rootId = [...document.querySelectorAll(tab)].find((el) => el.textContent.trim() === label)
    ?.getAttribute('data-workspace-root');
  const rows = [...document.querySelectorAll('aside[aria-label="素材库"] [data-folder-path]')];
  return rootId && rows.length === 2 && rows.every((row) => row.getAttribute('data-drop-root-id') === rootId) &&
    JSON.stringify(rows.map((row) => row.getAttribute('data-folder-path')).sort()) === JSON.stringify(['', folder]) &&
    rows[0].querySelector('[data-root-id]')?.textContent.trim() === label;
}, tabButton, fixture.label, fixture.folder));
const tagCount = (count) => until(`global tag ${tag} with local count ${count}`,
  async () => await text(`${tagButton} > span:last-child`) === String(count) && await shown(tagButton));
const inspectorEmpty = () => until('selection cleared; no lingering note/rights editor', async () =>
  (await text(byId('inspector'))).includes('选择素材以查看详情') &&
  !await shown(inspectorName) && !await shown(noteBox) && !await shown(rights('card')));

async function grid(expected) {
  const files = expected.map(({ file }) => file).sort();
  await until(`exact grid contents: ${files.join(', ') || '(empty)'}`, () => evaluate((names) => {
    const cards = [...document.querySelectorAll('[data-asset-id]')];
    const visible = cards.filter((entry) => entry.checkVisibility());
    const displayed = visible.map((entry) => [...entry.querySelectorAll('[title]')]
      .find((item) => /\.png$/i.test(item.title))?.title ?? '').sort();
    const count = document.querySelector('[data-testid="hit-count"]')?.textContent.trim();
    return count === names.length.toLocaleString() && visible.length === cards.length &&
      JSON.stringify(displayed) === JSON.stringify(names) &&
      (names.length > 0 || [...document.querySelectorAll('p')].some((entry) =>
        entry.textContent.trim() === '当前筛选下没有素材' && entry.checkVisibility()));
  }, files));
}

async function bothLocalTabs() {
  await until('two exact local tabs and one labeled online entry', () => evaluate((locals, online) => {
    const labels = [...document.querySelectorAll(locals)].filter((el) => el.checkVisibility())
      .map((el) => el.textContent.trim()).sort();
    const net = [...document.querySelectorAll(online)].filter((el) => el.checkVisibility());
    return JSON.stringify(labels) === JSON.stringify(['PaperLib', 'SfxLib']) &&
      net.length === 1 && net[0].textContent.trim() === '素材网';
  }, tabButton, onlineButton));
}

function tabPoint(fixture) {
  return until(`hittable local tab ${fixture.label}`, () => evaluate((query, label) => {
    const tab = [...document.querySelectorAll(query)].find((el) => el.textContent.trim() === label);
    if (!tab || tab.disabled) return null;
    tab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const rect = tab.getBoundingClientRect();
    const x = Math.floor((rect.left + rect.right) / 2);
    const y = Math.floor((rect.top + rect.bottom) / 2);
    return tab.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
  }, tabButton, fixture.label));
}

async function switchTo(fixture, point) {
  await click(point ?? await tabPoint(fixture));
  await waitActive(fixture);
  await grid([fixture]);
  await sidebar(fixture);
}

async function fill(selector, next, blur = false) {
  await clickSelector(selector);
  const selectAll = { key: 'a', code: 'KeyA', windowsVirtualKeyCode: 65, modifiers: 2 };
  await cdp.send('Input.dispatchKeyEvent', { ...selectAll, type: 'rawKeyDown' });
  await cdp.send('Input.dispatchKeyEvent', { ...selectAll, type: 'keyUp' });
  if (next) await cdp.send('Input.insertText', { text: next });
  else await key('Backspace', 'Backspace', 8);
  assert.equal(await value(selector), next, `Input did not render ${selector}`);
  if (blur) await evaluate((query) => document.querySelector(query).blur(), selector);
}

async function select(fixture) {
  await click(await until(`hittable fixture ${fixture.file}`, () => evaluate(card, fixture.file, 'point')));
  await until(`selected ${fixture.file} with loaded note and rights editors`, async () =>
    await text(inspectorName) === fixture.file && await value(noteBox) !== null &&
    await value(rights('platform-asset-id')) !== null);
  await rightsSettled();
}

const rightsSettled = async () => {
  await until('rights load/save complete', () => evaluate((query) =>
    document.querySelector(query)?.getAttribute('aria-busy') === 'false', rights('card')));
  assert.equal(await shown(rights('error')), false, 'Copyright card displays an error');
};

const rightsBadge = () => evaluate((query) => document.querySelector(query)?.dataset.effectiveBadge, rights('status-menu'));

async function assertA() {
  assert.equal(await value(noteBox), note);
  assert.equal(await value(rights('platform-asset-id')), sourceId);
  assert.equal(await value(rights('url')), sourceUrl);
  assert.equal(await rightsBadge(), 'free_commercial');
  assert(await shown(tagChip), 'A tag is not assigned in the inspector');
  await tagCount(1);
}

async function assertB() {
  await select(B);
  assert.equal(await value(noteBox), '', 'A note leaked into B');
  assert.equal(await value(rights('platform-asset-id')), '', 'A source identifier leaked into B');
  assert.equal(await value(rights('url')), '', 'A source URL leaked into B');
  assert.equal(await rightsBadge(), 'unverified', 'A rights status leaked into B');
  assert.equal(await shown(tagChip), false, 'A tag membership leaked into B');
  await tagCount(0);
}

async function seed() {
  const scans = await evaluate(async (paths) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const settings = await invoke('get_settings');
    await invoke('update_settings', { settings: { ...settings, close_to_tray: false } });
    const initial = await invoke('list_roots');
    if (initial.length) throw new Error('Expected a fresh isolated library');
    const scans = [];
    for (const path of paths) {
      const { root_id: rootId } = await invoke('add_root', { path });
      scans.push(await invoke('scan_root', { rootId, forceRehash: false }));
    }
    return scans;
  }, [A.path, B.path]);
  for (const scan of scans) {
    assert(scan.complete && scan.files_seen === 1 && scan.indexed === 1 && scan.thumbs_failed === 0,
      `Synthetic root was not indexed cleanly: ${JSON.stringify(scan)}`);
  }
  await cdp.reload();
}

async function primary() {
  await seed();
  await bothLocalTabs();
  await clickSelector(onlineButton);
  await until('visible STEP 12-D online placeholder', async () =>
    await shown(onlinePanel) && (await text(onlinePanel)).includes('素材网标签将在 STEP 12-D 接入'));
  await switchTo(A);
  await until('online placeholder closed by local tab', async () => !await shown(onlinePanel));
  await select(A);
  const bPoint = await tabPoint(B);
  const noteStart = performance.now();
  await fill(noteBox, note);
  assert(await evaluate((query) => document.activeElement === document.querySelector(query), noteBox));
  assert.equal(await text('section[aria-label="备注编辑"] [role="status"]'), '待保存');
  assert(performance.now() - noteStart < 500, 'Note already reached the debounce threshold before switching');
  await switchTo(B, bPoint);
  await inspectorEmpty();
  await select(B);
  assert.equal(await value(noteBox), '', 'A pending note leaked into B');
  await switchTo(A);
  await select(A);
  assert.equal(await value(noteBox), note, 'Pending A note was dropped on root switch');
  await fill(rights('platform-asset-id'), sourceId, true);
  await rightsSettled();
  await clickSelector(rights('status-menu'));
  await clickSelector(rights('status-royalty_free'));
  await rightsSettled();
  await fill(tagInput, tag);
  await key('Enter', 'Enter', 13);
  await until('new tag assigned to A', () => shown(tagChip));
  await fill(rights('url'), sourceUrl);
  assert(await evaluate((query) => document.activeElement === document.querySelector(query), rights('url')));
  await switchTo(B, bPoint);
  await inspectorEmpty();
  await assertB();
  await clickSelector(tagButton);
  await grid([]);
  await until('B tag filter active', async () => await pressed(tagButton) === 'true');
  await clickSelector(tagButton);
  await grid([B]);

  await fill(searchBox, '朱红符号');
  await grid([]);
  await fill(searchBox, sharedSearch);
  await grid([B]);
  await clickSelector(crossButton);
  await until('cross-library search active', async () => await pressed(crossButton) === 'true');
  if (await value(searchBox) !== sharedSearch) await fill(searchBox, sharedSearch);
  await grid([A, B]);
  await fill(searchBox, '朱红符号');
  await grid([A]);
  await clickSelector(crossButton);
  await until('cross-library search closed', async () => await pressed(crossButton) === 'false');
  await waitActive(B);
  if (await value(searchBox)) await fill(searchBox, '');
  await grid([B]);
  await sidebar(B);
  await tagCount(0);
  await clickSelector('button[aria-label="卸载素材库 PaperLib"]');
  const detachDialog = 'dialog[open][aria-labelledby="detach-library-heading"]';
  await until('detach confirmation states local files are untouched', async () =>
    (await text(detachDialog)).includes('绝不会删除本地文件夹或素材文件'));
  await key('Escape', 'Escape', 27);
  await until('detach confirmation canceled', async () => !await shown(detachDialog));
  await bothLocalTabs();
  await waitActive(B);
  await grid([B]);
  console.log('primary: detach_cancel_safe=true; local_tabs=PaperLib,SfxLib; online_placeholder=visible; sidebar_child_isolation=true; A_note=flushed_on_switch; A_rights=edited_before_switch; B_isolated=true; B_tag_count=0; B_tag_hits=0; cross_filename_hits=2; cross_note_hits=PaperLib; returned_to=SfxLib');
}

async function restart() {
  // No reload or tab click precedes this assertion: it must be restored by a new native app instance.
  await bothLocalTabs();
  await waitActive(B);
  await grid([B]);
  await sidebar(B);
  await inspectorEmpty();
  await assertB();
  await switchTo(A);
  await inspectorEmpty();
  await select(A);
  await assertA();
  await switchTo(B);
  for (const fixture of [A, B]) {
    assert.equal((await readFile(resolve(fixture.path, fixture.folder, fixture.file))).toString('base64'), fixture.png,
      `Original fixture bytes changed for ${fixture.label}`);
  }
  console.log('restart: initial_active=B; B_tag_count=0; B_metadata=isolated; A_note=exact; A_rights=exact; A_tag_count=1; originals=unchanged');
}

try {
  // connect() also injects these observers on reload; cover the existing document without reloading it.
  await evaluate(() => {
    addEventListener('securitypolicyviolation', (event) =>
      console.error('Content Security Policy violation: ' + event.effectiveDirective));
    addEventListener('unhandledrejection', (event) => console.error('Unhandled rejection: ' + String(event.reason)));
  });
  if (phase === 'primary') await primary();
  else await restart();
  await sleep(500); // Include late console and runtime reports before disconnecting.
} finally {
  cdp.close();
  for (const [kind, messages] of Object.entries(cdp.diagnostics)) {
    console.log(`phase=${phase}; cdp_${kind}=${messages.size}`);
    for (const message of messages) console.log(`  ${message}`);
  }
}
for (const [kind, messages] of Object.entries(cdp.diagnostics)) assert.equal(messages.size, 0, `Unexpected CDP ${kind}`);
