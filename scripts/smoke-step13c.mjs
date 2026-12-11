// 职责：通过隔离 Release 验证 MCP 场景或主窗口新手引导。
// 输入：已验证 SHA-256 的 Release 副本、临时 MP3、Node、回环端口及验收场景。
// 输出：真实协议、实时 UI、场景断言、脱敏存储与隔离清理证据。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstat, readFile, readdir } from 'node:fs/promises';
import { join, normalize } from 'node:path';
import { runIsolated, scanStorage } from './smoke-step13c-runtime.mjs';
import { until } from './smoke-step12d-cdp.mjs';
import { exerciseMatrix } from './smoke-step13c-matrix.mjs';
import { exerciseRights } from './smoke-step13c-rights.mjs';
import { exerciseOnboarding } from './smoke-onboarding.mjs';
import { exerciseUpdate } from './smoke-update.mjs';

const [root, launcher, hash, ffmpeg, ffprobe, scenario = 'matrix'] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash) && ffmpeg && ffprobe &&
  ['matrix', 'organize', 'rights', 'onboarding', 'update'].includes(scenario), 'Run scripts/smoke-step13c.ps1.');
assert(Number(process.versions.node.split('.')[0]) >= 22, 'Requires Node.js 22 or newer');
const library = join(root, 'FixtureLibrary');
const inbox = '未分类', destination = '音效', targetTag = '恐怖';
const fixtures = [['scary-tone.mp3', 'scary'], ['creepy-tone.mp3', 'creepy']];
const mergeTool = 'clipex_merge_or_rename_tags', moveTool = 'clipex_batch_move_assets';
const protocol = '2025-03-26';
const testId = (name) => `[data-testid="${name}"]`;
const enabled = '[data-mcp-enable]', writes = '[data-mcp-write]';
const portInput = '[data-mcp-port]', saveButton = '[data-mcp-save]';
const undoBar = '[data-mcp-undo-bar]', undoButton = '[data-mcp-undo]';
const isUuid = (value) => typeof value === 'string' && /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(value);
const invoke = (page, command, args = {}) => page.eval((name, payload) => window.__TAURI_INTERNALS__.invoke(name, payload), command, args);
const visible = (page, description, selector) => page.wait(description, (sel) => !!document.querySelector(sel)?.getClientRects().length, selector);
const absent = (page, description, selector) => page.wait(description, (sel) => !document.querySelector(sel)?.getClientRects().length, selector);
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');
const readBytes = (dir, name) => readFile(join(library, dir, name));
let token;

async function seedFixture(page) {
  await page.wait('Tauri initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
  const { thumbs_root_dir: thumbs } = await invoke(page, 'runtime_paths');
  assert.equal(normalize(thumbs).toLowerCase(), normalize(join(root, 'data', 'thumbs')).toLowerCase(), 'Not using isolated app data');
  assert.deepEqual(await invoke(page, 'list_roots'), [], 'Isolation did not open an empty library');
  const settings = await invoke(page, 'get_settings');
  const updated = await invoke(page, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  assert.equal(updated.close_to_tray, false);
  // Only fixture setup uses existing IPC, because the mount picker is a native window.
  const { root_id: rootId } = await invoke(page, 'add_root', { path: library });
  assert(isUuid(rootId), 'Mount did not produce a library UUID');
  const scan = await invoke(page, 'scan_root', { rootId, forceRehash: false });
  assert(scan.complete && scan.indexed === fixtures.length, 'Synthetic MP3 index incomplete');
  const cards = () => invoke(page, 'list_asset_cards', { query: { root_id: rootId, media_type: null, offset: 0, limit: 10 } });
  const { items, total } = await cards();
  assert.equal(total, fixtures.length);
  assert(fixtures.every(([name]) => items.some((card) => card.file_name === name && card.media_type === 'audio' && isUuid(card.asset_id))));
  // Metadata and waveforms are produced by the guarded worker after the fast index commits.
  await until('synthetic MP3 metadata and waveforms', async () => (await cards()).items.filter((card) =>
    items.some(({ asset_id }) => asset_id === card.asset_id) && card.ext === 'mp3' &&
    card.duration_ms > 0 && card.thumb_status === 'ready' && card.thumb_rel_path).length === fixtures.length);
  const assets = [];
  for (const [name, tag] of fixtures) {
    const item = items.find((card) => card.file_name === name);
    assert(item?.media_type === 'audio' && isUuid(item.asset_id), `Missing indexed fixture ${name}`);
    const change = { field: 'tags', add: [tag], remove: [] };
    assert.equal((await invoke(page, 'edit_assets_recorded', { assetIds: [item.asset_id], change })).length, 1);
    assets.push({ id: item.asset_id, name, tag, sha256: digest(await readBytes(inbox, name)) });
  }
  assert.equal(new Set(assets.map(({ sha256 }) => sha256)).size, fixtures.length, 'Fixtures must have different contents');
  // Initial fixture setup is followed by one ordinary renderer reload. Writes/undo below never reload.
  await page.send('Page.reload');
  const rootTab = `[data-workspace-root="${rootId}"]`;
  await visible(page, 'mounted fixture library shown', rootTab);
  if (!await page.eval((sel) => document.querySelector(sel)?.getAttribute('aria-pressed') === 'true', rootTab)) await page.click(rootTab);
  await visible(page, 'mounted fixture library active', `${rootTab}[aria-pressed=true]`);
  return { rootId, assets };
}

async function configure(page, transport, allowWrites = true) {
  await page.click(testId('open-settings'));
  const tab = 'dialog[open] #settings-tab-mcp';
  await visible(page, 'MCP settings tab available', tab);
  await page.click(tab);
  await visible(page, 'MCP settings tab selected', `${tab}[aria-selected=true]`);
  await visible(page, 'MCP preferences loaded', `${enabled}:enabled`);
  assert(await page.eval((a, b) => !document.querySelector(a)?.checked && !document.querySelector(b)?.checked, enabled, writes),
    'MCP or write permission was not off by default');
  await page.click(enabled);
  await page.write(portInput, String(transport.port));
  await page.wait('selected isolated MCP port in settings', (sel, port) => document.querySelector(sel)?.value === String(port), portInput, transport.port);
  if (allowWrites) await page.click(writes);
  await page.wait('service and write switches match the scenario', (a, b, expected) =>
    document.querySelector(a)?.checked && document.querySelector(b)?.checked === expected, enabled, writes, allowWrites);
  await transport.releaseMcp();
  await page.click(saveButton);
  await page.wait('MCP shows the isolated loopback listener in settings', (port) =>
    document.querySelector('[data-mcp-status]')?.textContent.includes(`127.0.0.1:${port}`), transport.port);
  await transport.verifyMcp();
  const endpoint = `http://127.0.0.1:${transport.port}/mcp`;
  try {
    // Explicitly use the existing copy-config IPC, not the OS clipboard or normal status/DOM.
    const result = await invoke(page, 'mcp_copy_client_config');
    const entry = JSON.parse(result.client_config).mcpServers.clipex;
    if (entry.url !== endpoint) throw new Error('Copied URL did not match the owned isolated MCP socket');
    token = /^Bearer ([A-Za-z0-9_-]{43})$/.exec(entry.headers.Authorization)?.[1];
    if (!token) throw new Error('Copied config did not provide a valid isolated Bearer token');
  } catch {
    // Do not include JSON parse input, arbitrary client config, or raw IPC error in output.
    throw new Error('Could not obtain valid MCP credentials from the isolated copy-config IPC');
  }
  assert(!await page.eval((secret) => document.documentElement.outerHTML.includes(secret) ||
    [...document.querySelectorAll('input,textarea')].some((field) => field.value.includes(secret)), token),
  'MCP token was visible in the settings DOM');
  if (await page.eval(() => !!document.querySelector('dialog[open]'))) await page.click('dialog[open] [aria-label="关闭设置"]');
  await absent(page, 'settings dialog closed', 'dialog[open]');
  return endpoint;
}

async function connect(endpoint) {
  let id = 0;
  const post = (request, auth = true, initialized = true) => fetch(endpoint, {
    method: 'POST', redirect: 'error', signal: AbortSignal.timeout(15000),
    headers: { 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream',
      ...(initialized ? { 'MCP-Protocol-Version': protocol } : {}),
      ...(auth ? { Authorization: `Bearer ${token}` } : {}) },
    body: JSON.stringify({ jsonrpc: '2.0', ...request }),
  });
  const unauthorized = await post({ method: 'tools/list', id: ++id }, false, false);
  assert.equal(unauthorized.status, 401, 'Real MCP transport accepted a missing token');
  await unauthorized.arrayBuffer();
  async function rpc(method, params, initialized = true) {
    const requestId = ++id;
    const response = await post({ method, params, id: requestId }, true, initialized);
    assert.equal(response.status, 200, `${method} HTTP status`);
    assert(/^application\/json\b/i.test(response.headers.get('content-type') ?? ''), `${method} did not return MCP JSON`);
    const body = await response.json();
    assert(body.jsonrpc === '2.0' && body.id === requestId, `${method} JSON-RPC correlation failed`);
    if (body.error) {
      const code = body.error.data?.code;
      const label = typeof code === 'string' && /^[a-z_]{1,40}$/.test(code) ? code : 'unspecified';
      throw Object.assign(new Error(`${params?.name ?? method} returned RPC ${Number(body.error.code)} (${label})`),
        { rpcCode: Number(body.error.code), toolCode: label });
    }
    return body.result;
  }
  const hello = await rpc('initialize', { protocolVersion: protocol, capabilities: {}, clientInfo: { name: 'ClipEX isolated smoke', version: '1' } }, false);
  assert(hello.protocolVersion === protocol && hello.serverInfo?.name === 'ClipEX' && hello.capabilities?.tools, 'MCP initialize negotiation failed');
  const notice = await post({ method: 'notifications/initialized' });
  assert.equal(notice.status, 202, 'MCP initialized notification status');
  assert.equal((await notice.arrayBuffer()).byteLength, 0);
  const { tools } = await rpc('tools/list', {});
  assert(Array.isArray(tools), 'MCP tools/list did not return tools');
  for (const name of ['clipex_list_libraries', mergeTool, moveTool, 'clipex_list_recent_batches', 'clipex_undo_batch']) {
    assert(tools.some((tool) => tool.name === name && tool.inputSchema?.type === 'object'), `MCP tools/list missing ${name}`);
  }
  return { tools, toolCount: tools.length, async call(name, args = {}) {
    // Only retry explicit pre-write refusals, never replay an uncertain write.
    const deadline = Date.now() + 5000;
    for (;;) {
      const result = await rpc('tools/call', { name, arguments: args });
      assert.equal(result?.content?.[0]?.type, 'text', `MCP ${name} lacked text`);
      const text = result.content[0].text;
      assert(!text.includes(token) && !/[A-Za-z]:[\\/]|FOREIGN KEY constraint failed|no such table/i.test(text),
        `MCP ${name} returned private data`);
      const parsed = JSON.parse(text);
      if (!result.isError) return parsed;
      const { code, retry_after_ms: retry } = parsed.error;
      const delay = code === 'scan_busy' ? 75 : code === 'rate_limited' && Number.isInteger(retry) ? retry : 0;
      if (delay <= 0 || Date.now() + delay >= deadline) {
        throw new Error(`MCP ${name} failed (${code})`);
      }
      await new Promise(resolve => setTimeout(resolve, delay));
    }
  } };
}

async function expectLibraryCount(client, rootId, count) {
  const { items } = await client.call('clipex_list_libraries');
  assert(items.length === 1 && items[0].root_id === rootId && items[0].uncategorized_count === count,
    `MCP isolated library or 未分类 count mismatch (expected ${count})`);
}

function expectTags(page, merged) {
  const expected = merged ? [[targetTag, '2']] : fixtures.map(([, tag]) => [tag, '1']);
  return page.wait('live sidebar exact tags and counts', (items) => {
    const nodes = [...document.querySelectorAll('[data-tag-prefix]')].filter((node) => node.getClientRects().length);
    return nodes.length === items.length && items.every(([tag, count]) => nodes.some((node) =>
      node.dataset.tagPrefix === tag && node.lastElementChild?.textContent.trim() === count));
  }, expected);
}

function expectInbox(page, assetIds) {
  return page.wait(`live inbox count and card identities (${assetIds.length})`, (expected) => {
    const pane = document.querySelector('[data-inbox-pane]');
    if (!pane?.getClientRects().length || document.querySelector('[data-inbox-count]')?.textContent.trim() !== String(expected.length)) return false;
    const actual = [...pane.querySelectorAll('[data-asset-id]')].map((card) => card.dataset.assetId).sort();
    return JSON.stringify(actual) === JSON.stringify(expected.sort());
  }, assetIds);
}

async function expectAssets(page, assets, folder, merged) {
  const other = folder === inbox ? destination : inbox;
  for (const { id, name, tag, sha256 } of assets) {
    await assert.rejects(lstat(join(library, other, name)), { code: 'ENOENT' });
    assert.equal(digest(await readBytes(folder, name)), sha256, `Moved MP3 bytes changed: ${name}`);
    const detail = await invoke(page, 'get_asset_detail', { assetId: id });
    assert.equal(detail.card.asset_id, id, 'Asset identity changed');
    assert.equal(normalize(detail.abs_path).toLowerCase(), normalize(join(library, folder, name)).toLowerCase(), 'Indexed path does not match physical file');
    assert.deepEqual(detail.tags, [merged ? targetTag : tag], 'Indexed asset tags were not restored');
  }
  assert.deepEqual((await readdir(join(library, folder))).sort(), assets.map(({ name }) => name).sort());
}

function expectBatch(batch, count) {
  assert(isUuid(batch?.batch_id) && batch.affected_count === count && !batch.undone && batch.summary?.trim(), 'MCP returned an invalid write batch');
}

function showUndo(page, batch) {
  return page.wait('latest batch rendered in visible undo bar', (sel, summary) => {
    const bar = document.querySelector(sel);
    return !!bar?.getClientRects().length && bar.textContent.includes(summary);
  }, undoBar, batch.summary);
}

async function exercise(page, transport) {
  const { rootId, assets } = await seedFixture(page);
  const ids = assets.map((item) => item.id);
  await page.click('[data-inbox-toggle]');
  await expectInbox(page, ids);
  await expectTags(page, false);
  const client = await connect(await configure(page, transport));
  await expectInbox(page, ids);
  await expectLibraryCount(client, rootId, assets.length);
  await absent(page, 'no undo bar before a write', undoBar);
  await expectAssets(page, assets, inbox, false);

  const merge = await client.call(mergeTool, { mode: 'merge', source_tags: fixtures.map(([, tag]) => tag), target_tag: targetTag, dry_run: false });
  expectBatch(merge, assets.length);
  await expectTags(page, true);
  await showUndo(page, merge);
  await expectAssets(page, assets, inbox, true);

  const move = await client.call(moveTool, { asset_ids: ids, target_rel_dir: destination, create_dir_if_missing: true, dry_run: false });
  expectBatch(move, assets.length);
  assert.notEqual(move.batch_id, merge.batch_id);
  await expectInbox(page, []);
  await expectTags(page, true);
  await showUndo(page, move);
  await visible(page, 'destination appeared in the live sidebar', `[data-folder-path="${destination}"]`);
  await expectLibraryCount(client, rootId, 0);
  await expectAssets(page, assets, destination, true);

  // Both undo actions are real mouse clicks on the desktop renderer, never a direct tool call.
  await page.click(`${undoBar} ${undoButton}`);
  await expectInbox(page, ids);
  await expectTags(page, true);
  await showUndo(page, merge);
  await expectLibraryCount(client, rootId, assets.length);
  await expectAssets(page, assets, inbox, true);
  await page.click(`${undoBar} ${undoButton}`);
  await expectTags(page, false);
  await expectInbox(page, ids);
  await absent(page, 'undo bar cleared after reversing both operations', undoBar);
  await expectAssets(page, assets, inbox, false);
  const { items } = await client.call('clipex_list_recent_batches');
  for (const { batch_id } of [merge, move]) assert(items.some((item) => item.batch_id === batch_id && item.undone === true), 'UI undo was not recorded');
  return { toolsDiscovered: client.toolCount, protocol, fixtureMp3s: assets.length, mergedTag: targetTag,
    destination, inboxCounts: [assets.length, 0, assets.length], uiUndos: 2, assetIdsAndBytesRestored: true,
    liveStorage: await scanStorage(root, token, true) };
}

function report(error) {
  for (const issue of error instanceof AggregateError ? error.errors : [error]) {
    const redact = (value) => token ? String(value).replaceAll(token, '[MCP token redacted]') : String(value);
    console.error(redact(issue.stack ?? issue));
    if (issue.cause) console.error(`Cause: ${redact(issue.cause.stack ?? issue.cause)}`);
  }
}

async function exerciseRightsScenario(page, transport) {
  const fixture = await seedFixture(page);
  const client = await connect(await configure(page, transport, false));
  const rights = await exerciseRights(page, client, { ...fixture, library, invoke });
  return { scenario, toolsDiscovered: client.toolCount, protocol, ...rights,
    liveStorage: await scanStorage(root, token, true) };
}

try {
  const matrix = async (page, transport) => {
    const fixture = await seedFixture(page);
    const client = await connect(await configure(page, transport));
    const result = await exerciseMatrix(client, { ...fixture, library, root, ipc: (name, args) => invoke(page, name, args) });
    return { scenario, protocol, ...result, liveStorage: await scanStorage(root, token, true) };
  };
  const onboarding = (page) => exerciseOnboarding(page, root, (name, args) => invoke(page, name, args));
  const update = (page) => exerciseUpdate(page, root, (name, args) => invoke(page, name, args));
  const task = { rights: exerciseRightsScenario, organize: exercise, matrix, onboarding, update }[scenario];
  const evidence = await runIsolated({ root, launcher, hash, ffmpeg, ffprobe }, task);
  const storage = ['onboarding', 'update'].includes(scenario) ? undefined : await scanStorage(root, token);
  console.log(JSON.stringify({ status: 'PASS', ...evidence, storage }));
} catch (error) {
  report(error);
  process.exitCode = 1;
}
