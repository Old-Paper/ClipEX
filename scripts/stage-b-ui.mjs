// 职责：通过实际 WebView2 设置和素材列表操作双向同步及处置确认。
// 输入：通过归属核验的 Release 页面、隔离挂载 ID 和媒体冲突摘要。
// 输出：可信点击、风险警告、窄屏无遮挡动作和最终可见素材卡证据。
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { invoke } from './phase4-ui.mjs';
import { sha } from './stage-b-evidence.mjs';

const test = id => `[data-testid="${id}"]`;
const panel = '#settings-panel-sync';
const media = test('sync-media-conflicts');
const row = test('sync-media-conflict');
const menu = ['sync-media-keep-local', 'sync-media-keep-remote', 'sync-media-keep-both'];
const labels = ['保留本地版', '保留云端版', '分别保留两版'];
const viewport = { width: 460, height: 880, deviceScaleFactor: 1, mobile: false };
const status = page => invoke(page, 'get_sync_status');

export async function openSettings(page) {
  await page.click(test('open-settings'));
  await page.click('#settings-tab-sync');
  await page.wait('real sync settings', s => !!document.querySelector(s)?.getClientRects().length, panel);
}

export async function health(page, expected) {
  await page.wait(`health card displays ${expected}`, (selector, state) => document.querySelector(selector)?.dataset.state === state, test('bisync-health'), expected);
}

export async function prepare(page, mode, beforeCommit) {
  const button = test(`bisync-${mode}`);
  const confirm = test('bisync-prepare-confirm');
  assert(await page.eval(s => document.querySelector(s)?.disabled, test('bisync-run')),
    'ordinary bisync must be disabled before preparing');
  assert(!await page.eval(s => !!document.querySelector(s), confirm));
  await page.click(button);
  const warning = await page.wait(`${mode} risk disclosure`, s => document.querySelector(s)?.closest('[role="group"]')?.innerText, confirm);
  for (const text of ['--resync', '不只是试运行', '覆盖', '备份']) assert(warning.includes(text));
  await beforeCommit(); // Merely opening the warning may not change disk or health.
  await page.click(confirm);
  await health(page, 'ready');
  await page.wait('ordinary bisync unlocked after preparation', s => document.querySelector(s)?.disabled === false, test('bisync-run'));
  return warning.split('\n')[0];
}

export async function runOrdinary(page, label) {
  const previous = (await status(page)).last_sync_at ?? 0;
  await page.click(test('bisync-run'));
  return until(`ordinary ${label} completed with fresh successful status`, async () => {
    const next = await status(page);
    assert.equal(next.last_error, null, JSON.stringify(next.last_error));
    return next.state === 'idle' && next.last_sync_at > previous && next.last_sync_at;
  }, 30000);
}

export async function waitRows(page, expected, timeout = 12000) {
  return until(`media UI has ${expected} exact conflict(s)`, () => page.eval((selector, count) => {
    const rows = [...document.querySelectorAll(selector)];
    if (rows.length !== count) return false;
    if (!count && !document.querySelector('[data-testid="sync-media-conflicts"]')?.innerText.includes('暂无待处理的媒体冲突。')) return false;
    return rows.map(row => row.querySelector('p').textContent);
  }, row, expected), timeout);
}

function pointerCanReach(element) {
  const { x, y, width, height } = element.getBoundingClientRect();
  const content = [...element.childNodes].filter(node => node.nodeType === Node.TEXT_NODE);
  const textFits = content.every(node => {
    const range = document.createRange();
    range.selectNodeContents(node);
    return [...range.getClientRects()].every(rect => rect.left >= x - 1 && rect.right <= x + width + 1
      && rect.top >= y - 1 && rect.bottom <= y + height + 1);
  });
  const inset = 4;
  const points = [[x + width / 2, y + height / 2], [x + inset, y + inset],
    [x + width - inset, y + inset], [x + inset, y + height - inset], [x + width - inset, y + height - inset]];
  const visible = x >= 0 && y >= 0 && x + width <= innerWidth && y + height <= innerHeight;
  return { visible: width > 0 && height > 0 && visible && textFits &&
    points.every(([x, y]) => element.contains(document.elementFromPoint(x, y))),
  x, y, width, height, label: element.innerText, enabled: !element.disabled };
}

function narrowGeometry(prefix, ids, test) {
  const buttons = ids.map(id => document.querySelector(`${prefix} [data-testid="${id}"]`));
  if (buttons.some(button => !button)) return false;
  const controls = buttons.map(test);
  const section = document.querySelector('[data-testid="sync-media-conflicts"]');
  if (controls.some(item => !item.enabled || !item.visible) || section.scrollWidth > section.clientWidth + 1) return false;
  return { width: innerWidth, height: innerHeight, sectionWidth: section.clientWidth, controls };
}

async function chooseOnlyFixtureRoot(page, selector, rootId) {
  const alreadySelected = await page.wait('enabled target dropdown with only the isolated mount', (selector, rootId) => {
    const field = document.querySelector(selector);
    if (!(field instanceof HTMLSelectElement) || field.disabled) return false;
    if (field.options.length !== 2 || field.options[0].value !== '' || field.options[1].value !== rootId) {
      throw Error('Unexpected target mount options');
    }
    field.focus();
    return { selected: field.value === rootId };
  }, selector, rootId);
  if (!alreadySelected.selected) {
    const key = { key: 'ArrowDown', code: 'ArrowDown', windowsVirtualKeyCode: 40 };
    await page.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
  }
  await page.wait('native target selected', (sel, id) => document.querySelector(sel)?.value === id, selector, rootId);
}

export async function narrowProof(page, screenshot, targetRowIndex, rootId) {
  await page.send('Emulation.setDeviceMetricsOverride', viewport);
  try {
    const prefix = `${media} li:nth-child(${targetRowIndex + 1})`;
    const select = `${prefix} ${test('sync-media-conflict-root')}`;
    assert.deepEqual(await page.eval((prefix, ids) => ids.map(id => document.querySelector(`${prefix} [data-testid="${id}"]`)?.disabled), prefix, menu), [true, true, true]);
    await chooseOnlyFixtureRoot(page, select, rootId);
    // Scroll the full action group once. Then sample the text and the clickable interior at five points per button.
    const geometry = await until('three enabled controls fit together in the narrow viewport', async () => {
      await page.eval((prefix, first) => document.querySelector(`${prefix} [data-testid="${first}"]`)?.parentElement.scrollIntoView({ block: 'center' }), prefix, menu[0]);
      await delay(80);
      return page.eval(Function('prefix', 'ids', `return (${narrowGeometry})(prefix, ids, (${pointerCanReach}));`), prefix, menu);
    });
    assert.equal(geometry.width, viewport.width);
    assert.deepEqual(geometry.controls.map(item => item.label), labels);
    const { data } = await page.send('Page.captureScreenshot', { format: 'png', fromSurface: true });
    const png = Buffer.from(data, 'base64');
    assert.equal(png.readUInt32BE(16), viewport.width);
    assert.equal(png.readUInt32BE(20), viewport.height);
    if (screenshot) await writeFile(screenshot, png, { flag: 'wx' });
    return { ...geometry, screenshotSha256: sha(png), screenshotBytes: png.length, screenshot: screenshot || null };
  } finally {
    await page.send('Emulation.clearDeviceMetricsOverride');
  }
}

export async function resolve(page, fixture, rootId, existing, beforeCommit) {
  const shown = await waitRows(page, existing);
  const idx = shown.indexOf(fixture.path);
  assert(idx >= 0, `Conflict not shown: ${fixture.path}`);
  const rowSelector = `${media} li:nth-child(${idx + 1})`;
  const select = `${rowSelector} ${test('sync-media-conflict-root')}`;
  await chooseOnlyFixtureRoot(page, select, rootId);
  await page.click(`${rowSelector} ${test(`sync-media-${fixture.action}`)}`);
  const confirm = `${rowSelector} ${test('sync-media-confirm')}`;
  const warning = await page.wait(`review ${fixture.action}`, s => document.querySelector(s)?.closest('[role="group"]')?.innerText, confirm);
  assert(warning.includes('不会覆盖') && warning.includes('更新本地交换目录和云端'));
  await beforeCommit();
  await page.click(confirm);
  const next = await waitRows(page, existing - 1, 45000);
  assert(!next.includes(fixture.path));
  return warning.split('\n')[0];
}

export async function visibleCards(page, rows) {
  await page.click('[aria-label="关闭设置"]');
  await page.wait('settings dismissed', s => !document.querySelector(s), panel);
  const expected = rows.map(({ id, name }) => ({ id, title: name.split('/').at(-1) })).sort((a, b) => a.id.localeCompare(b.id));
  return page.wait('rendered gallery contains the exact SQLite card IDs and names', expected => {
    const actual = [...document.querySelectorAll('[data-asset-id]')].map(card => ({
      id: card.dataset.assetId,
      title: card.querySelector('[data-asset-title]')?.title ?? [...card.querySelectorAll('[title]')]
        .find(span => span.title.endsWith('.wav'))?.title,
    })).sort((a, b) => a.id.localeCompare(b.id));
    return JSON.stringify(actual) === JSON.stringify(expected) && actual;
  }, expected);
}

export async function trustedControls(page) {
  const events = await page.eval(() => window.__stageBSmoke.clicks);
  assert(events.every(event => event.trusted));
  for (const [control, hits] of Object.entries({ 'bisync-initialize': 1, 'bisync-recover': 1, 'bisync-prepare-confirm': 2,
    'bisync-run': 3, 'sync-media-confirm': 3, ...Object.fromEntries(menu.map(id => [id, 1])) })) {
    assert.equal(events.filter(event => event.control === control).length, hits, `unexpected trusted clicks on ${control}`);
  }
  return events;
}
