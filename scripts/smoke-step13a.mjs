// 职责：驱动真实 Release 的 AI 设置、三种媒体识别、当前库队列与重启复验。
// 输入：PowerShell 分配的隔离测试根、同哈希启动器、FFmpeg/FFprobe 与本地 Mock。
// 输出：可复验的 UI、持久化、隐私、控制台与 Job 断言；失败返回非零。
import assert from 'node:assert/strict';
import { readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { fixtures, model, startMock } from './smoke-step13a-mock.mjs';
import { fixtureDigests, note, rootName, runIsolated, scanStorage, scrub, secret, tail } from './smoke-step13a-runtime.mjs';

const [root, launcher, hash, ffmpeg, ffprobe] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash) && ffmpeg && ffprobe, 'Run scripts/smoke-step13a.ps1.');
const context = { root, launcher, hash, ffmpeg, ffprobe };
const settings = '[data-testid=open-settings]';
const closeSettings = '[aria-label="关闭设置"]';
const tag = fixtures[0].moods[0];
const id = (testId) => `[data-testid="${testId}"]`;
const field = (name) => id(`ai-${name}`);
const invoke = (page, name, args = {}) => page.eval((cmd, input) => window.__TAURI_INTERNALS__.invoke(cmd, input), name, args);
const exists = (page, label, selector) => page.wait(label, (sel) => !!document.querySelector(sel)?.getClientRects().length, selector);
const card = (assetId) => `[data-asset-id="${assetId}"]`;
const tagButton = `section[aria-label="标签"] [data-tag-prefix="${tag}"]`;

// Retry only idempotent navigation/selection, never a provider action or an unknown outcome.
function clickToState(page, label, button, state, present = true) {
  return until(label, async () => {
    if (await page.eval((sel) => !!document.querySelector(sel)?.getClientRects().length, state) === present) return true;
    await page.click(button);
    return false;
  });
}

async function openAiSettings(page) {
  const tab = '#settings-tab-ai';
  await clickToState(page, 'settings dialog visible', settings, `dialog[open] ${tab}`);
  await clickToState(page, 'settings AI tab selected', tab, `${tab}[aria-selected=true]`);
  await exists(page, 'AI disclosure rendered', field('disclosure'));
}

async function checkbox(page, name, desired, defaultValue) {
  const selector = field(name);
  await exists(page, `AI setting ${name}`, selector);
  const before = await page.eval((sel) => document.querySelector(sel)?.checked, selector);
  assert.equal(typeof before, 'boolean', `AI setting ${name} is not a checkbox`);
  if (defaultValue !== undefined) assert.equal(before, defaultValue);
  if (before !== desired) await page.click(selector);
  await page.wait(`${name} set to ${desired}`, (sel, value) => document.querySelector(sel)?.checked === value, selector, desired);
}

async function maskedKey(page) {
  await exists(page, 'masked AI key hint rendered', field('masked-key'));
  const view = await page.eval((sel, keyField) => ({
    mask: document.querySelector(sel).textContent.trim(),
    input: document.querySelector(keyField).value,
    visible: document.body.innerText,
    markup: document.documentElement.outerHTML,
    allValues: [...document.querySelectorAll('input,textarea')].map((el) => el.value),
  }), field('masked-key'), field('api-key'));
  assert(view.mask.includes(`****${tail}`) || view.mask.includes(`••••${tail}`), 'Key suffix was not masked');
  assert.equal(view.input, '', 'Key input was not cleared');
  assert(!view.visible.includes(secret) && !view.markup.includes(secret) && !view.allValues.some((value) => value.includes(secret)),
    'Complete key exposed in host DOM or field value');
  return view.mask;
}

async function prepareLibrary(page) {
  await page.wait('Tauri host initialized', () => !!window.__TAURI_INTERNALS__?.invoke);
  assert.deepEqual(await invoke(page, 'list_roots'), [], 'Isolation opened a non-empty library');
  const config = await invoke(page, 'get_settings');
  await invoke(page, 'update_settings', { settings: { ...config, close_to_tray: false } });
  // The folder picker is native; only the mount and initial scan use IPC.
  const { root_id: rootId } = await invoke(page, 'add_root', { path: join(root, rootName) });
  assert.match(rootId, /^[a-f0-9-]{36}$/i);
  const summary = await invoke(page, 'scan_root', { rootId, forceRehash: false });
  assert(summary.complete && summary.indexed === fixtures.length && summary.ffmpeg_available,
    `Incomplete synthetic fixture scan: ${JSON.stringify(summary)}`);
  assert.equal((await invoke(page, 'list_roots')).length, 1);
  return { rootId, scan: summary };
}

async function loadCards(page, rootId) {
  const rootTab = `[data-workspace-root="${rootId}"]`;
  await clickToState(page, 'isolated fixture library tab selected', rootTab, `${rootTab}[aria-pressed=true]`);
  const ids = await page.wait('all four synthetic cards in the actual grid', (names) => {
    const cards = [...document.querySelectorAll('[data-asset-id]')];
    const matches = names.map((name) => {
      const stem = name.slice(0, name.lastIndexOf('.'));
      return cards.find((item) => item.textContent.includes(stem))?.dataset.assetId;
    });
    return matches.every(Boolean) ? matches : false;
  }, fixtures.map(({ filename }) => filename));
  assert.equal(new Set(ids).size, fixtures.length);
  return ids;
}

async function selectCard(page, assetId) {
  const selector = card(assetId);
  await clickToState(page, 'selected fixture card', selector, `${selector}[data-selected=true]`);
}

async function saveHandwritten(page, assetId) {
  await selectCard(page, assetId);
  await page.write('#asset-note', note);
  await page.wait('handwritten note acknowledged by UI', () =>
    document.querySelector('section[aria-label="备注编辑"] [role=status]')?.textContent === '已保存');
  const detail = await invoke(page, 'get_asset_detail', { assetId });
  assert.equal(detail.note_body, note);
  assert(detail.note_updated_at !== null, 'The note has no version');
  return detail.note_updated_at;
}

async function configure(page, mock) {
  await openAiSettings(page);
  assert.equal(mock.requests.length, 0, 'Disabled AI sent a request');
  await page.select(field('provider'), 'custom_or_local');
  await page.write(field('base-url'), mock.origin);
  await page.write(field('model-id'), model);
  await page.write(field('api-key'), secret);
  await checkbox(page, 'enabled', true, false);
  await checkbox(page, 'audio-enabled', true, false);
  await page.click(field('save-config'));
  await exists(page, 'AI settings save feedback', field('settings-result'));
  const mask = await maskedKey(page);
  assert.equal(mock.requests.length, 0, 'Saving settings sent a request without the test action');
  await page.click(field('test-connection'));
  await page.wait('successful connection text from live settings', (sel) => {
    const el = document.querySelector(sel);
    return !!el?.getClientRects().length && /成功|通过|已连接/.test(el.textContent);
  }, field('test-result'));
  assert.deepEqual(mock.requests.map(({ kind }) => kind), ['probe']);
  await clickToState(page, 'settings closed', closeSettings, 'dialog[open] #settings-tab-ai', false);
  return mask;
}

async function expectSuggestion(page, fixture) {
  const expected = Object.fromEntries(['asset_category', 'summary', 'moods', 'keywords'].map((key) => [key, fixture[key]]));
  await page.wait(`real inspector suggestion: ${fixture.kind}/${fixture.asset_category}`, (result) => {
    const visible = (testId) => [...document.querySelectorAll(`[data-testid="ai-${testId}"]`)]
      .filter((item) => item.getClientRects().length).map((item) => item.textContent.trim());
    return visible('result').length === 1 &&
      visible('category').some((text) => text.includes(result.asset_category)) &&
      visible('summary').includes(result.summary) &&
      result.moods.every((mood) => visible('mood').includes(mood)) &&
      result.keywords.every((word) => visible('keyword').includes(word));
  }, expected);
}

async function expectNote(page, assetId, version) {
  await page.wait('handwritten note still shown verbatim', (body) => document.querySelector('#asset-note')?.value === body, note);
  const detail = await invoke(page, 'get_asset_detail', { assetId });
  assert.equal(detail.note_body, note);
  assert.equal(detail.note_updated_at, version, 'AI wrote or touched the original note');
}

async function expectTag(page, assetId) {
  await page.wait('sidebar tag published immediately with count 1', (sel, name) => {
    const row = document.querySelector(sel);
    const [label, count] = row?.querySelectorAll('span') ?? [];
    return !!row?.getClientRects().length && label?.textContent === name && count?.textContent === '1';
  }, tagButton, tag);
  assert.deepEqual(await invoke(page, 'list_tags', { rootId: null }), [{ tag, asset_count: 1 }]);
  const detail = await invoke(page, 'get_asset_detail', { assetId });
  assert.deepEqual(detail.tags, [tag]);
}

async function analyze(page, rootId, mock) {
  const ids = await loadCards(page, rootId);
  const noteVersion = await saveHandwritten(page, ids[0]);
  const mask = await configure(page, mock);
  for (let i = 0; i < 3; ++i) {
    await selectCard(page, ids[i]);
    await page.click(field('recognize'));
    try {
      await expectSuggestion(page, fixtures[i]);
    } catch (error) {
      const diagnostics = await page.eval(async (assetId, rootId) => {
        const call = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args)
          .catch((failure) => ({ error_code: failure?.code ?? 'ipc_rejected' }));
        const queue = await call('ai_queue_status', {});
        const result = await call('ai_get_asset', { assetId, rootId });
        return { queue: queue?.last_error_code ?? queue?.error_code, result: result?.error_code ?? null };
      }, ids[i], rootId).catch(() => null);
      console.error(`AI inspector diagnostic: ${scrub(JSON.stringify(diagnostics))}`);
      throw error;
    }
    if (i === 0) {
      await expectNote(page, ids[i], noteVersion);
      await page.click(field('mood'));
      await expectTag(page, ids[i]);
      await expectNote(page, ids[i], noteVersion);
    }
  }
  assert.deepEqual(mock.requests.map(({ kind }) => kind), ['probe', 'image', 'audio', 'video']);
  await clickToState(page, 'batch controls opened', field('queue'), '#ai-queue-controls');
  await clickToState(page, 'batch consent rendered', field('queue-start'), field('queue-start-confirm'));
  await page.click(field('queue-start-confirm'));
  await until('batch recognized the uncached fixture', () => mock.requests.length === 5, 45000);
  await page.wait('batch queue returned idle', (sel) => document.querySelector(sel)?.dataset.phase === 'idle', field('queue-state'));
  await clickToState(page, 'batch controls closed', field('queue'), '#ai-queue-controls', false);
  await selectCard(page, ids[3]);
  await expectSuggestion(page, fixtures[3]);
  const liveStorage = await scanStorage(root); // Includes WAL/SHM when present before graceful shutdown.
  return { ids, noteVersion, mask, tag, sidebarCount: 1, manual: 3, batch: 1, liveStorage };
}

async function verifyRestart(page, rootId, previous) {
  const ids = await loadCards(page, rootId);
  assert.deepEqual(ids, previous.ids, 'Asset identity changed after restart');
  for (let i = 0; i < ids.length; ++i) {
    await selectCard(page, ids[i]);
    await expectSuggestion(page, fixtures[i]);
    if (i === 0) {
      await expectTag(page, ids[i]);
      await expectNote(page, ids[i], previous.noteVersion);
    }
  }
  await openAiSettings(page);
  assert.equal(await maskedKey(page), previous.mask);
  assert.equal(await page.eval((sel) => document.querySelector(sel)?.value, field('model-id')), model);
  await clickToState(page, 'settings closed', closeSettings, 'dialog[open] #settings-tab-ai', false);
  return { persistedResults: ids.length, persistedTags: 1, plaintextInDom: 0 };
}

async function checkStage() {
  const stage = await readdir(join(root, 'clipex_ai_stage')).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  });
  assert.deepEqual(stage, [], 'Temporary AI stage still has entries after exit');
}

const mock = await startMock(context);
try {
  const before = await fixtureDigests(root);
  const setup = await runIsolated(context, 'fresh isolated library setup', prepareLibrary);
  assert.equal(mock.requests.length, 0);
  const initial = await runIsolated(context, 'AI analysis and adoption', (page) => analyze(page, setup.rootId, mock));
  await checkStage();
  const preRestartStorage = await scanStorage(root);
  const restarted = await runIsolated(context, 'persisted analysis after restart', (page) => verifyRestart(page, setup.rootId, initial));
  await delay(200);
  assert.deepEqual(mock.errors, [], 'Offline Mock contract failed');
  assert.deepEqual(mock.requests.map(({ kind }) => kind), ['probe', 'image', 'audio', 'video', 'image'],
    'Unexpected or missing local requests, including after restart');
  assert.deepEqual(await fixtureDigests(root), before, 'Original fixture files changed');
  await checkStage();
  const storage = await scanStorage(root);
  console.log(JSON.stringify({ status: 'PASS', mock: mock.origin, requests: mock.requests,
    setup, initial, restarted, preRestartStorage, storage, sourceFilesUnchanged: true, stagedPayloads: 0 }));
} catch (error) {
  for (const issue of mock.errors) console.error(`Offline Mock: ${scrub(issue)}`);
  const failures = error instanceof AggregateError ? error.errors : [error];
  for (const failure of failures) {
    console.error(scrub(failure.stack ?? failure));
    if (failure.cause) console.error(`Cause: ${scrub(failure.cause.stack ?? failure.cause)}`);
  }
  process.exitCode = 1;
} finally {
  await mock.close();
}
