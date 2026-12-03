// 职责：以真实 WebView2 控件验收版权卡、文件导入、完整复制模板和重启持久化。
// 输入：经 Job 归属校验的回环 CDP 端口、隔离合成库、合成证书及运行阶段。
// 输出：界面断言和逐类 CDP 诊断；仅捕获隔离渲染器的复制文本，不接触系统剪贴板。
import assert from 'node:assert/strict';
import { lstat, readFile, realpath } from 'node:fs/promises';
import { basename, dirname, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { card, center, connect, until } from './smoke-step12a-cdp.mjs';

const [, , port, libraryArg, certificateArg, phase] = process.argv;
assert(/^\d+$/.test(port) && +port > 0 && +port <= 65535 && libraryArg && certificateArg &&
  ['primary', 'restart'].includes(phase), 'Run via smoke-step12b.ps1');
const root = await realpath(dirname(libraryArg));
assert.equal(root.toLowerCase(), (await realpath(process.env.CLIPEX_MEDIA_SMOKE_ROOT)).toLowerCase());
assert.equal(dirname(root).toLowerCase(), (await realpath(process.env.TEMP)).toLowerCase());
assert.match(basename(root), /^clipex-step11a-[a-f0-9-]+$/i);
const library = resolve(root, 'library');
const certificateFile = resolve(root, 'step12b-certificate.txt');
assert.equal(resolve(libraryArg).toLowerCase(), library.toLowerCase());
assert.equal(resolve(certificateArg).toLowerCase(), certificateFile.toLowerCase());
assert((await lstat(library)).isDirectory(), 'Fixture library must not be a link');
assert((await lstat(certificateFile)).isFile(), 'Fixture certificate must be a regular file');

const file = 'rights-fixture.wav';
const note = 'STEP 12-B fixture note: keep this manual text unchanged.';
const certificate = 'STEP 12-B synthetic certificate\nAsset ID: 1200345\nFixture only; no real license granted.';
assert.equal(await readFile(certificateFile, 'utf8'), certificate);
const source = {
  platform: 'Pixabay',
  author: 'ClipEX Smoke Author',
  title: 'Pixabay Content License',
  'platform-asset-id': '1200345',
  date: '2026-06-15',
  url: 'https://example.invalid/clipex/rights/1200345',
};
const expectedDispute = [
  'I am requesting a review of this Content ID claim. Please review the saved Pixabay license certificate and confirm that it covers this use.',
  '',
  'Asset Source: Pixabay (https://example.invalid/clipex/rights/1200345)',
  'Creator: ClipEX Smoke Author',
  'Asset ID: 1200345',
  'License Type: Pixabay Content License',
  '',
  '--- Official License Certificate ---',
  certificate,
].join('\n');
const expectedCredit = '素材：ClipEX Smoke Author · 来源：Pixabay（https://example.invalid/clipex/rights/1200345）';

function observeClipboard() {
  const writes = [];
  const clipboard = navigator.clipboard;
  if (!clipboard) return;
  Object.defineProperty(clipboard, 'writeText', {
    value: async (text) => { writes.push(String(text)); },
  });
  Object.defineProperty(window, '__step12bClipboard', { value: () => writes.slice() });
}

const cdp = await connect(port, observeClipboard);
const { evaluate, click, send } = cdp;
const testId = (id) => `[data-testid="${id}"]`;
const rights = (id) => testId(`rights-${id}`);
const details = rights('certificate-details');
const inputNote = '#asset-note';
const point = (selector) => until(`hittable ${selector}`, () => evaluate(center, selector, true));
const clickSelector = async (selector) => click(await point(selector));
const value = (selector) => evaluate((query) => document.querySelector(query)?.value ?? null, selector);
const disabled = (selector) => evaluate((query) => document.querySelector(query)?.disabled ?? null, selector);
const shown = (selector) => evaluate((query) => {
  const node = document.querySelector(query);
  return Boolean(node?.getClientRects().length &&
    (!node.closest('details:not([open])') || node.closest('summary')) && node.checkVisibility());
}, selector);
const text = (selector) => evaluate((query) => document.querySelector(query)?.textContent.trim() ?? '', selector);
const clipboard = () => evaluate(() => window.__step12bClipboard?.());
const settled = () => until('rights card finished load/save', () => evaluate((query) =>
  document.querySelector(query)?.getAttribute('aria-busy') === 'false', rights('card')));

async function selectFixture() {
  await click(await until('visible fixture card', () => evaluate(card, file, 'point')));
  await until('selected fixture rights card and note', async () =>
    await text(testId('inspector-filename')) === file && await shown(rights('card')) && await shown(inputNote));
  await settled();
}

async function blur(selector) {
  await evaluate((query) => document.querySelector(query).blur(), selector);
}

async function fill(selector, next) {
  await clickSelector(selector);
  const selectAll = { key: 'a', code: 'KeyA', windowsVirtualKeyCode: 65, modifiers: 2 };
  await send('Input.dispatchKeyEvent', { ...selectAll, type: 'rawKeyDown' });
  await send('Input.dispatchKeyEvent', { ...selectAll, type: 'keyUp' });
  await send('Input.insertText', { text: next });
  assert.equal(await value(selector), next, `Input did not render ${selector}`);
  await blur(selector);
}

async function fillDate(next) {
  const selector = rights('date');
  // Date controls render OS-locale segments. Use Chromium's native ISO setter, not a locale-specific keystroke sequence.
  await evaluate((query, date) => {
    const input = document.querySelector(query);
    if (input?.type !== 'date' || input.disabled) throw new Error('Expected editable native date input');
    input.focus();
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, date);
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new Event('change', { bubbles: true }));
  }, selector, next);
  assert.equal(await value(selector), next);
  await blur(selector);
}

async function statusIs(status) {
  return evaluate((query) => {
    const control = document.querySelector(query);
    return control?.checked === true || control?.getAttribute('aria-pressed') === 'true' ||
      control?.getAttribute('aria-checked') === 'true';
  }, rights(`status-${status}`));
}

const badgeIs = (badge) => evaluate((query, expected) =>
  document.querySelector(query)?.dataset.effectiveBadge === expected, rights('status-menu'), badge);

async function setStatus(status) {
  await clickSelector(rights('status-menu'));
  await clickSelector(rights(`status-${status}`));
  await settled();
  assert(await statusIs(status), `Expected saved manual status ${status}`);
  assert.equal(await shown(rights(`status-${status}`)), false, 'Status menu did not close after selection');
}

async function assertSource() {
  for (const [key, expected] of Object.entries(source)) {
    assert.equal(await value(rights(key)), expected, `Unexpected persisted source field ${key}`);
  }
  assert(await statusIs('royalty_free'), 'Expected persisted royalty-free status');
  assert.equal(await disabled(rights('open-url')), false, 'Saved synthetic HTTPS source is not openable');
  assert.equal(await value(inputNote), note, 'Rights changes altered the manual asset note');
}

async function assertCollapsed() {
  const closed = await evaluate((query) => {
    const panel = document.querySelector(query);
    return panel instanceof HTMLDetailsElement && !panel.open && Boolean(panel.querySelector(':scope > summary'));
  }, details);
  assert(closed, 'Certificate native details is not collapsed');
  assert.equal(await shown(rights('certificate-text')), false, 'Collapsed certificate text is visible');
}

async function importFile() {
  await send('DOM.enable');
  const { root: { nodeId: documentId } } = await send('DOM.getDocument', { depth: 0 });
  const selector = `${details} input[type="file"]${rights('certificate-file')}`;
  const { nodeId } = await send('DOM.querySelector', { nodeId: documentId, selector });
  assert(nodeId, 'Expected a real certificate file input');
  await send('DOM.setFileInputFiles', { nodeId, files: [certificateFile] });
  await until('certificate file rendered in card', async () => await value(rights('certificate-text')) === certificate);
  await settled();
  assert.match(await text(rights('certificate-status')), /^授权证书 · 已保存 · .+ UTC$/);
}

async function assertCopy(action, feedback, expected, previous) {
  assert.equal(await disabled(rights(`copy-${action}`)), false, `${action} copy unavailable`);
  await clickSelector(rights(`copy-${action}`));
  await until(`${action} copy success feedback`, async () =>
    await shown(rights('copy-feedback')) && await text(rights('copy-feedback')) === feedback);
  assert.deepEqual(await clipboard(), [...previous, expected], `Complete ${action} clipboard payload`);
}

async function prepareLibrary() {
  const scan = await evaluate(async (path) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const settings = await invoke('get_settings');
    await invoke('update_settings', { settings: { ...settings, close_to_tray: false } });
    const { root_id: rootId } = await invoke('add_root', { path });
    return invoke('scan_root', { rootId, forceRehash: false });
  }, library);
  assert(scan, 'scan_root gave no result');
  await cdp.reload();
  assert.deepEqual(await clipboard(), [], 'Clipboard sink did not initialize after isolated reload');
  await selectFixture();
  assert(await badgeIs('unverified'), 'Fresh asset must not assume a license');
  assert.equal(await shown(rights('status-unknown')), false, 'Status choices are visible by default');
  assert(await shown(rights('usage-rule')), 'Backend usage rule is missing');
  assert(await shown(rights('unverified')), 'Unverified status warning missing');
  await clickSelector(rights('status-menu'));
  assert(await shown(rights('certificate-auto')), 'Automatic certificate badge explanation missing');
  assert.deepEqual(await evaluate(() => Array.from(
    document.querySelectorAll('button[data-testid^="rights-status-"][aria-pressed]'), (button) => button.dataset.testid,
  )), ['royalty_free', 'attribution_required', 'paid_commercial', 'non_commercial', 'unknown'].map((status) => `rights-status-${status}`));
  await clickSelector(rights('status-menu'));
  await fill(inputNote, note);
  await until('manual note save feedback', async () =>
    await text('section[aria-label="备注编辑"] [role="status"]') === '已保存');
  await assertCollapsed();
  assert.equal(await disabled(rights('copy-certificate')), true, 'Empty certificate copy is not disabled');
}

async function primary() {
  const sites = await evaluate(() => window.__TAURI_INTERNALS__.invoke('portal_sites'));
  assert.equal(sites.find(({ id }) => id === 'pixabay')?.url, 'https://pixabay.com/');
  await prepareLibrary();
  for (const [key, next] of Object.entries(source)) {
    if (key === 'date') await fillDate(next);
    else await fill(rights(key), next);
    await settled();
    assert.equal(await shown(rights('error')), false, `Saving ${key} displayed an error`);
  }
  await setStatus('royalty_free');
  assert(await badgeIs('free_commercial'));
  assert(await shown(rights('certificate-recommended')));
  await assertSource();
  await clickSelector(`${details} > summary`);
  await importFile();
  await clickSelector(`${details} > summary`);
  await assertCollapsed();
  await assertCopy('certificate', '已复制证书原文', certificate, []);
  await assertCollapsed();
  assert(await badgeIs('pixabay_certified'), 'Saved Pixabay certificate did not upgrade the badge');
  assert.equal(await shown(rights('certificate-recommended')), false);
  await assertCopy('dispute', '已复制申诉文案', expectedDispute, [certificate]);
  await setStatus('attribution_required');
  assert(await badgeIs('attribution_commercial'));
  assert.equal(await text(rights('attribution')), expectedCredit);
  await assertCopy('credit', '已复制简介署名', expectedCredit, [certificate, expectedDispute]);
  await setStatus('non_commercial');
  assert(await badgeIs('non_commercial'));
  await until('reference-only notice', () => shown(rights('reference')));
  assert.equal(await disabled(rights('copy-dispute')), true, 'Reference-only dispute is not disabled');
  await evaluate((query) => document.querySelector(query).click(), rights('copy-dispute'));
  assert.deepEqual(await clipboard(), [certificate, expectedDispute, expectedCredit], 'Reference-only emitted dispute text');
  await setStatus('royalty_free');
  if (await shown(rights('certificate-text'))) await clickSelector(`${details} > summary`);
  await assertCollapsed();
  await assertSource();
  console.log('primary: fields=6; certificate=standard-file-input; exact_copy=certificate,dispute,credit; feedback=3; reference_dispute=disabled; notes=unchanged');
}

async function restart() {
  await selectFixture();
  await until('persisted certificate badge rendered after native restart', () => badgeIs('pixabay_certified'));
  assert(await statusIs('royalty_free'), 'Certificate upgrade replaced the persisted manual status');
  await assertCollapsed();
  assert.match(await text(rights('certificate-status')), /^授权证书 · 已保存 · .+ UTC$/);
  await assertSource();
  await clickSelector(`${details} > summary`);
  await until('persisted certificate visible after restart', async () =>
    await shown(rights('certificate-text')) && await value(rights('certificate-text')) === certificate);
  await clickSelector(`${details} > summary`);
  await assertCollapsed();
  console.log('restart: fields=6; status=royalty_free; certificate=exact,collapsed; manual_note=unchanged');
}

try {
  await send('Emulation.setDeviceMetricsOverride', { width: 1100, height: 740, deviceScaleFactor: 1, mobile: false });
  await cdp.reload();
  if (phase === 'primary') await primary();
  else await restart();
  await sleep(500); // Collect delayed console/runtime events before disconnecting.
  assert.equal(await shown(rights('error')), false, 'Copyright card displays an error');
} finally {
  cdp.close();
  for (const [kind, messages] of Object.entries(cdp.diagnostics)) {
    console.log(`phase=${phase}; cdp_${kind}=${messages.size}`);
    for (const message of messages) console.log(`  ${message}`);
  }
}
for (const [kind, messages] of Object.entries(cdp.diagnostics)) assert.equal(messages.size, 0, `Unexpected CDP ${kind}`);
