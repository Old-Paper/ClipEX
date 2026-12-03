// 职责：驱动隔离 Release 的预设、双库识别、局部排序与显式语义查询。
// 输入：同哈希测试根、两份合成素材及仅回环的人工应答。
// 输出：界面、范围、隐私、降级、持久化、控制台与 Job 断言；失败返回非零。
import assert from 'node:assert/strict';
import { readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { runIsolated, scanStorage, scrub, secret, tail } from './smoke-step13a-runtime.mjs';
import { expansionQuery, fixtureDigests, fixtures, localQuery, model, startMock } from './smoke-step13b-mock.mjs';

const [root, launcher, hash, ffmpeg, ffprobe] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash) && ffmpeg && ffprobe, 'Run scripts/smoke-step13b.ps1.');
const context = { root, launcher, hash, ffmpeg, ffprobe };
const id = (value) => `[data-testid="${value}"]`;
const ai = (value) => id(`ai-${value}`);
const card = (assetId) => `[data-asset-id="${assetId}"]`;
const invoke = (page, name, args = {}) => page.eval((cmd, input) => window.__TAURI_INTERNALS__.invoke(cmd, input), name, args);
const visible = (page, selector) => page.eval((sel) => !!document.querySelector(sel)?.getClientRects().length, selector);
const shown = (page, selector) => until(`visible ${selector}`, () => visible(page, selector));
const search = 'input[aria-label="搜索文件名、标签、备注和本地 AI 摘要"]';
const status = ai('search-status');

async function clickToState(page, button, state, expected = true) {
  return until(`navigation: ${state} = ${expected}`, async () => {
    if (await visible(page, state) === expected) return true;
    await page.click(button);
    return false;
  });
}

async function openSettings(page) {
  const tab = '#settings-tab-ai';
  await clickToState(page, id('open-settings'), `dialog[open] ${tab}`);
  await clickToState(page, tab, `${tab}[aria-selected=true]`);
}

const closeSettings = (page) => clickToState(page, '[aria-label="关闭设置"]', 'dialog[open] #settings-tab-ai', false);

async function configForm(page) {
  await shown(page, ai('provider'));
  return page.eval(() => {
    const field = (name) => document.querySelector(`[data-testid="ai-${name}"]`);
    return {
      preset: field('provider').value, provider: field('custom-kind')?.value ?? null,
      base: field('base-url').value, model: field('model-id').value,
      readonly: field('base-url').readOnly && field('model-id').readOnly,
      enabled: field('enabled').checked, audio: field('audio-enabled').checked,
      thinking: field('disable-thinking')?.checked ?? null, guide: field('setup-guide').open,
      interval: field('batch-throttle').checked ? Number(field('batch-interval-seconds').value) : 0,
    };
  });
}

async function maskedKey(page) {
  await shown(page, ai('masked-key'));
  const result = await page.eval(() => ({
    mask: document.querySelector('[data-testid="ai-masked-key"]').textContent.trim(),
    field: document.querySelector('[data-testid="ai-api-key"]').value,
    markup: document.documentElement.outerHTML,
    values: [...document.querySelectorAll('input,textarea')].map((field) => field.value),
  }));
  assert(result.mask.includes(`****${tail}`) || result.mask.includes(`••••${tail}`), 'Expected masked synthetic key suffix');
  assert.equal(result.field, '', 'Key field retained plaintext after save');
  assert(!result.markup.includes(secret) && !result.values.some((value) => value.includes(secret)), 'Full key in DOM');
  return result.mask;
}

const customExpected = (origin) => ({ preset: 'custom_or_local', provider: 'local', base: origin,
  model, readonly: false, enabled: true, audio: true, thinking: false, guide: false, interval: 4.2 });

async function configure(page, mock) {
  await clickToState(page, ai('semantic-search'), 'dialog[open] #settings-tab-ai[aria-selected=true]');
  const qwen = await configForm(page);
  assert.deepEqual(qwen, { preset: 'qwen_omni', provider: null, base: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    model: 'qwen3.8-omni-flash', readonly: true, enabled: false, audio: true, thinking: true, guide: true, interval: 0 });
  assert(await visible(page, ai('preset-console')), 'Official preset guide lacked console action');
  assert(await page.eval(() => ['计费', '不联网', '不会发送完整原件、路径、文件名或手写备注']
    .every((warning) => document.querySelector('[data-testid="ai-disclosure"]').innerText.includes(warning))));
  await page.click(ai('setup-guide-toggle'));
  await until('guide collapses on explicit toggle', async () => !(await configForm(page)).guide);
  await page.select(ai('provider'), 'gemini');
  const gemini = await configForm(page);
  assert.deepEqual([gemini.base, gemini.model, gemini.readonly, gemini.interval],
    ['https://generativelanguage.googleapis.com', 'gemini-3.1-flash-lite', false, 4.2]);
  await page.write(ai('model-id'), 'gemini-3.5-flash-lite');
  assert.equal((await configForm(page)).model, 'gemini-3.5-flash-lite');
  await page.select(ai('provider'), 'deepseek');
  const deepseek = await configForm(page);
  assert.deepEqual([deepseek.base, deepseek.model, deepseek.readonly, deepseek.audio, deepseek.thinking, deepseek.interval],
    ['https://api.deepseek.com/v1', 'deepseek-flash', true, false, true, 0]);
  await page.select(ai('provider'), 'custom_or_local');
  const custom = await configForm(page);
  assert.deepEqual([custom.provider, custom.base, custom.model, custom.readonly, custom.interval], ['local', '', '', false, 0]);
  await page.click(ai('batch-throttle'));
  await page.write(ai('base-url'), mock.origin);
  await page.write(ai('model-id'), model);
  await page.write(ai('api-key'), secret);
  await page.click(ai('enabled'));
  if (!(await configForm(page)).audio) await page.click(ai('audio-enabled'));
  await page.click(ai('save-config'));
  await shown(page, ai('settings-result'));
  const mask = await maskedKey(page);
  assert.deepEqual(await configForm(page), customExpected(mock.origin));
  assert.equal(mock.requests.length, 0, 'Preset switching or settings save contacted a provider');
  await closeSettings(page);
  return mask;
}

async function mountLibraries(page) {
  await page.wait('Tauri loaded', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
  assert.deepEqual(await invoke(page, 'list_roots'), [], 'Isolation opened a non-empty library');
  const settings = await invoke(page, 'get_settings');
  await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  const roots = [];
  // Mount picker is native; only initial mount and scan bypass rendered UI.
  for (const fixture of fixtures) {
    const { root_id: rootId } = await invoke(page, 'add_root', { path: join(root, fixture.folder) });
    assert.match(rootId, /^[a-f0-9-]{36}$/i);
    const scan = await invoke(page, 'scan_root', { rootId, forceRehash: false });
    assert(scan.complete && scan.indexed === 1 && scan.ffmpeg_available, `Synthetic scan: ${JSON.stringify(scan)}`);
    roots.push(rootId);
  }
  assert.equal((await invoke(page, 'list_roots')).length, 2);
  return { roots };
}

async function selectRoot(page, rootId) {
  const tab = `[data-workspace-root="${rootId}"]`;
  await clickToState(page, tab, `${tab}[aria-pressed=true]`);
}

function exactCards(page, ...assetIds) {
  return page.wait(`visible cards exactly ${assetIds.join(', ') || '(empty)'}`, (expected) => {
    const current = [...document.querySelectorAll('[data-asset-id]')].map((el) => el.dataset.assetId).sort();
    return JSON.stringify(current) === JSON.stringify(expected.sort());
  }, assetIds);
}

function scopedFacets(page, indices, active = ['', '']) {
  const expected = ['asset_category', 'moods'].map((key) => indices.flatMap((i) => fixtures[i].result[key]).sort());
  return page.wait(`facet stats for fixture indices ${indices} / selection ${active}`, (values, selected) =>
    ['category', 'mood'].every((kind, i) => {
      const select = document.querySelector(`[data-testid="ai-${kind}-filter"]`);
      if (!select || select.value !== selected[i]) return false;
      const listed = [...select.options].filter((item) => item.value).map((item) => item.textContent.trim()).sort();
      return JSON.stringify(listed) === JSON.stringify(values[i].map((value) => `${value} (1)`).sort());
    }), expected, active);
}

async function recognize(page, rootId, fixture) {
  await selectRoot(page, rootId);
  const assetId = await page.wait(`fixture card ${fixture.filename}`, (stem) => [...document.querySelectorAll('[data-asset-id]')]
    .find((item) => item.textContent.includes(stem))?.dataset.assetId, fixture.filename.split('.')[0]);
  await exactCards(page, assetId);
  await clickToState(page, card(assetId), `${card(assetId)}[data-selected=true]`);
  await page.write('#asset-note', fixture.note);
  await until('note persisted', async () => (await invoke(page, 'get_asset_detail', { assetId })).note_body === fixture.note);
  await page.click(ai('recognize'));
  await page.wait('inspector displays exact fixture analysis', (result) => {
    const values = (name) => [...document.querySelectorAll(`[data-testid="ai-${name}"]`)].map((element) => element.textContent);
    return values('category').some((text) => text.endsWith(result.asset_category)) && values('summary').includes(result.summary) &&
      result.moods.every((value) => values('mood').includes(value)) && result.keywords.every((value) => values('keyword').includes(value));
  }, fixture.result);
  const tag = fixture.result.moods[0];
  assert.deepEqual((await invoke(page, 'get_asset_detail', { assetId })).tags, [], 'Analysis automatically added a tag');
  await page.click(`${ai('mood')}[aria-label="添加为标签：${tag}"]`);
  await until('explicitly adopted tag persisted without touching note', async () => {
    const detail = await invoke(page, 'get_asset_detail', { assetId });
    return detail.note_body === fixture.note && detail.tags.length === 1 && detail.tags[0] === tag;
  });
  return assetId;
}

async function expectReason(page, assetId, ...words) {
  return page.wait('visible hit reason contains expected indexed terms', (selector, expected) => {
    const node = document.querySelector(selector);
    return !!node?.getClientRects().length && expected.every((word) => node.title.includes(word)) ? node.title : false;
  }, `${card(assetId)} ${ai('hit-reason')}`, words);
}

async function assertTags(page, rootId, expected) {
  const tags = await invoke(page, 'list_tags', { rootId });
  const known = fixtures.flatMap(({ result }) => result.moods);
  // The shared tag vocabulary remains visible; counts alone are root-scoped.
  assert.deepEqual(tags.map(({ tag, asset_count }) => [tag, asset_count]).sort(),
    known.map((tag) => [tag, expected.includes(tag) ? 1 : 0]).sort());
}

async function exercise(page, roots, mock) {
  await selectRoot(page, roots[0]);
  const mask = await configure(page, mock);
  const assetIds = [];
  for (const [i, fixture] of fixtures.entries()) assetIds.push(await recognize(page, roots[i], fixture));
  const [alpha, beta] = assetIds;
  for (const [i, id] of roots.entries()) await assertTags(page, id, fixtures[i].result.moods);
  await scopedFacets(page, [1]);
  const cross = '[data-workspace-cross-search]';
  await clickToState(page, cross, `${cross}[aria-pressed=true]`);
  await scopedFacets(page, [0, 1]);
  await page.select(ai('category-filter'), 'BGM配乐');
  await scopedFacets(page, [0, 1], ['BGM配乐', '']);
  await exactCards(page, alpha);
  await page.select(ai('mood-filter'), '明快');
  await scopedFacets(page, [0, 1], ['BGM配乐', '明快']);
  await exactCards(page);
  await selectRoot(page, roots[0]);
  await scopedFacets(page, [0]);
  await exactCards(page, alpha);
  await page.write(search, localQuery);
  await exactCards(page, alpha);
  const reason = await expectReason(page, alpha, 'BGM配乐', '钢琴');
  assert.equal(mock.requests.length, 2, 'Ordinary natural-language query contacted a provider');
  await selectRoot(page, roots[1]);
  await page.wait('root switch clears query', (selector) => document.querySelector(selector)?.value === '', search);
  await scopedFacets(page, [1]);
  await exactCards(page, beta);
  await page.write(search, localQuery);
  await exactCards(page);
  assert.equal(mock.requests.length, 2, 'Searching another scope contacted provider');
  await selectRoot(page, roots[0]);
  await page.write(search, expansionQuery);
  await exactCards(page);
  assert.equal(mock.requests.length, 2);
  await page.wait('explicit AI 搜索 label', (sel) => document.querySelector(sel)?.textContent.trim() === 'AI 搜索', ai('semantic-search'));
  await page.click(ai('semantic-search'));
  await page.wait('the three returned expansion terms are independently removable', (sel) => {
    const terms = [...document.querySelectorAll(sel)].map((node) => node.textContent.trim()).sort();
    return JSON.stringify(terms) === JSON.stringify(['BGM配乐', '安静', '钢琴'].sort());
  }, ai('expansion-chip'));
  await exactCards(page, alpha);
  await expectReason(page, alpha, 'BGM配乐');
  const remove = (term) => `${ai('expansion-chip')}[aria-label="移除扩写词：${term}"]`;
  for (const term of ['钢琴', '安静', 'BGM配乐']) {
    await page.click(remove(term));
    await until(`expansion chip ${term} removed`, async () => !(await visible(page, remove(term))));
  }
  await exactCards(page);
  await page.wait('ordinary search return button copy', (sel) => document.querySelector(sel)?.textContent.trim() === '返回本地搜索', ai('return-to-local'));
  await page.click(ai('return-to-local'));
  await page.wait('ordinary mode restored without clearing the query', (sel, field, query) =>
    !document.querySelector(sel)?.textContent.includes('AI 语义搜索结果：') && document.querySelector(field)?.value === query, status, search, expansionQuery);
  assert.equal(mock.requests.length, 3, 'Chip removal or ordinary search action made a provider request');
  await page.write(search, localQuery);
  await expectReason(page, alpha, '钢琴');
  await page.click(ai('semantic-search'));
  await shown(page, `${status}[data-degraded="true"]`);
  await exactCards(page, alpha);
  await expectReason(page, alpha, '钢琴');
  assert(!await page.eval(() => document.body.innerText.includes('MOCK_RATE_LIMIT_RAW_SENTINEL')), 'Raw provider error leaked to screen');
  assert.equal(mock.requests.length, 4);
  return { assetIds, mask, reason, rootFacets: 2, allRootFacets: 2, conjunctiveFilters: true };
}

async function restart(page, roots, before, mock) {
  await openSettings(page);
  assert.deepEqual(await configForm(page), customExpected(mock.origin));
  assert.equal(await maskedKey(page), before.mask);
  await closeSettings(page);
  for (const [i, rootId] of roots.entries()) {
    await selectRoot(page, rootId);
    await scopedFacets(page, [i]);
    await exactCards(page, before.assetIds[i]);
    await assertTags(page, rootId, fixtures[i].result.moods);
  }
  await selectRoot(page, roots[0]);
  await page.write(search, localQuery);
  await expectReason(page, before.assetIds[0], 'BGM配乐', '钢琴');
  return { persistedPresets: 1, persistedScopedTags: 2, persistedLocalIndex: true };
}

const mock = await startMock(root);
try {
  const digest = await fixtureDigests(root);
  const mounted = await runIsolated(context, 'mount fresh isolated libraries', mountLibraries);
  assert.equal(mock.requests.length, 0, 'Mount made provider requests');
  const exercised = await runIsolated(context, 'STEP 13-B settings and scoped search', (page) => exercise(page, mounted.roots, mock));
  const restarted = await runIsolated(context, 'STEP 13-B persisted settings and index', (page) => restart(page, mounted.roots, exercised, mock));
  await delay(250);
  assert.deepEqual(mock.errors, []);
  assert.deepEqual(mock.requests.map(({ kind, status }) => [kind, status ?? 200]),
    [['recognize', 200], ['recognize', 200], ['semantic', 200], ['semantic', 429]]);
  assert.deepEqual(await fixtureDigests(root), digest, 'Source fixture files changed');
  const stage = await readdir(join(root, 'clipex_ai_stage')).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  });
  assert.deepEqual(stage, [], 'Staged payloads remained');
  console.log(JSON.stringify({ status: 'PASS', mock: mock.origin, requests: mock.requests, mounted, exercised, restarted,
    storage: await scanStorage(root), stagedPayloads: 0, sourceFilesUnchanged: true }));
} catch (error) {
  for (const issue of mock.errors) console.error(`Offline Mock: ${scrub(issue)}`);
  for (const failure of error instanceof AggregateError ? error.errors : [error]) {
    console.error(scrub(failure.stack ?? failure));
    if (failure.cause) console.error(`Cause: ${scrub(failure.cause.stack ?? failure.cause)}`);
  }
  process.exitCode = 1;
} finally {
  await mock.close();
}
