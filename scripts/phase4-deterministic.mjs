// 职责：验证离线双站快捷保存中途重渲染、失败重试、终态及新文档重复。
// 输入：已验明归属的 WebView2、受控回环 HTTP 夹具、独立临时根及库 ID。
// 输出：受信 CDP 点击轨迹、精确请求次数、只读 SQLite 所见来源与唯一落盘。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { readFile, readdir, rename, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { samples, verifySave } from './phase4-evidence.mjs';
import { deterministicUi } from './phase4-deterministic-ui.mjs';
import { invoke } from './phase4-ui.mjs';

const dbFile = root => join(root, 'data', 'library.db');
const saveDir = root => join(root, 'FixtureLibrary', 'Saved');
const requestStem = (sample, n) => `phase4-${sample.kind === 'audio' ? 'sound' : 'pin'}-${n}`;

function rows(root) {
  const db = new DatabaseSync(dbFile(root), { readOnly: true });
  try {
    db.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=3000;');
    return db.prepare(`SELECT a.asset_id, a.size_bytes, l.root_id, l.rel_path, l.missing, l.file_name,
      m.media_type, r.source_url, r.license_status, r.author_name, r.certificate_text
      FROM assets a LEFT JOIN locations l USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
      LEFT JOIN asset_rights r USING(asset_id) ORDER BY r.source_url`).all().map(row => ({ ...row }));
  } finally { db.close(); }
}

async function checkDb(root, rootId, names, count) {
  const actual = rows(root);
  assert.equal(actual.length, count, 'isolation database asset count');
  const files = (await readdir(saveDir(root))).sort();
  assert.deepEqual(files, [...names].sort(), 'isolated directory changed unexpectedly');
  assert.deepEqual(actual.map(r => r.file_name).sort(), files);
  for (const row of actual) {
    const sample = samples.find(x => x.kind === row.media_type);
    assert(sample, 'unexpected persisted media type');
    assert.equal(row.root_id, rootId);
    assert.equal(row.rel_path.replaceAll('\\', '/'), `Saved/${row.file_name}`);
    assert.equal(row.size_bytes, (await stat(join(saveDir(root), row.file_name))).size);
    assert.equal(row.missing, 0);
    assert.equal(row.source_url, sample.page);
    assert.equal(row.license_status, 'unknown');
    assert.equal(row.author_name, '');
    assert.equal(row.certificate_text, '');
  }
  return actual;
}

async function checkRequests(root, stems) {
  const actual = (await readdir(root)).filter(name => name.endsWith('.request')).sort();
  assert.deepEqual(actual, stems.map(stem => `${stem}.request`).sort(), 'unexpected download attempt');
}

async function release(root, stem) {
  const signal = join(root, `${stem}.release`);
  await writeFile(`${signal}.tmp`, 'release', { flag: 'wx' });
  await rename(`${signal}.tmp`, signal);
}

function traceShape(trace, expected) {
  assert(trace.clicks >= expected.length, 'missing trusted CDP clicks');
  const grouped = new Map();
  for (const job of trace.jobs) {
    assert(typeof job.request === 'string' && job.request.length > 0);
    let group = grouped.get(job.request);
    if (!group) grouped.set(job.request, group = []);
    // A read-only status poll can replay the current state; it cannot add a job.
    if (group.at(-1)?.state !== job.state) group.push(job);
    else assert.deepEqual(group.at(-1), job);
  }
  assert.deepEqual([...grouped.values()].map(g => g.map(j => j.state)), expected.map(state => ['accepted', 'downloading', state]));
  return [...grouped.values()].map(g => g.at(-1));
}

async function diagnoseEnrichment(host, { root, hash, ffmpeg, ffprobe }, sample) {
  const db = new DatabaseSync(dbFile(root), { readOnly: true });
  const sha = bytes => createHash('sha256').update(bytes).digest('hex');
  const exists = file => stat(file).then(result => result.isFile(), () => false);
  try {
    db.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=3000;');
    const facts = db.prepare(`SELECT l.rel_path, a.size_bytes, m.media_type, m.width, m.height,
      m.thumb_status, m.thumb_rel_path FROM locations l JOIN assets a USING(asset_id)
      JOIN media_meta m USING(asset_id) JOIN asset_rights r USING(asset_id)
      WHERE l.missing = 0 AND r.source_url = ?`).all(sample.page);
    const readback = await Promise.all(facts.map(async row => ({ ...row,
      thumbOnDisk: row.thumb_rel_path ? await exists(join(root, 'data', 'thumbs', row.thumb_rel_path)) : false })));
    // Read-only IPC; cannot prioritize/resume work. Never log environment paths or the active editor name.
    const enrichment = await invoke(host, 'media_enrichment_status');
    const guard = await invoke(host, 'get_guard_status');
    const { active_editor_name, ...guardSummary } = guard;
    return { sqlite: readback, enrichment, guard: guardSummary, releaseSha256: hash,
      isolatedProfile: (await stat(join(root, 'data', 'portal_webview'))).isDirectory(),
      sidecarsPresent: { ffmpeg: await exists(ffmpeg), ffprobe: await exists(ffprobe) },
      fixtureSha256: sha(await readFile(join(root, sample.source))) };
  } finally { db.close(); }
}

export async function deterministicSite(host, { root, rootId, sample, names, requests, remote, reload, context }) {
  assert.equal(await readFile(join(root, 'phase4-fixture.marker'), 'utf8'), 'clipex-phase4-deterministic-v1');
  const isPin = sample.kind === 'image';
  const initial = names.length;
  await checkDb(root, rootId, names, initial);
  const ui = await deterministicUi(remote, sample);
  await ui.ready();
  const timings = [];
  let blockedPresses = 0;
  async function pressDisabled(page, state) {
    await page.click(state);
    blockedPresses++;
  }

  async function attempt(page, n, start, outcome, assertRerender) {
    const stem = requestStem(sample, n);
    const clickAt = performance.now();
    await page.click(start);
    requests.push(stem);
    try {
      await until(`${sample.id} entered HTTP attempt ${n}`, async () => (await stat(join(root, `${stem}.request`))).isFile(), 9000);
    } catch (error) {
      const seen = await page.trace();
      throw Error(`${error.message}; trusted_clicks=${seen.clicks} job_states=${seen.jobs.map(j => `${j.state}${j.code ? `:${j.code}` : ''}`).join(',')}`);
    }
    const requestAt = performance.now();
    const saving = await page.state('saving');
    const before = await page.trace();
    await pressDisabled(page, 'saving'); // CDP presses the physical position, even when disabled.
    if (assertRerender) {
      const oldReceipt = isPin ? await page.leavePin('saving') : null;
      await page.rerender();
      if (oldReceipt) {
        await page.leavePin('saving', oldReceipt.host);
        await page.ready();
      }
      await page.state('saving', isPin ? null : saving.host);
      await pressDisabled(page, 'saving');
    }
    await delay(250);
    assert.deepEqual((await page.trace()).jobs, before.jobs, 'blocked repeat changed the in-flight request');
    await checkRequests(root, requests);
    await checkDb(root, rootId, names, names.length);
    const releaseAt = performance.now();
    await release(root, stem);
    const terminal = await page.state(outcome);
    timings.push({ attempt: n, terminal: outcome, clickToRequestMs: Math.round(requestAt - clickAt),
      gateHeldMs: Math.round(releaseAt - requestAt), clickToTerminalMs: Math.round(performance.now() - clickAt) });
    console.log(JSON.stringify({ site: sample.id, transport: 'isolated loopback HTTP (not public latency)', ...timings.at(-1) }));
    return terminal;
  }

  const failed = await attempt(ui, 1, 'idle', 'failed', true);
  const failedReceipt = isPin ? await ui.leavePin('failed') : failed;
  assert(failedReceipt.statusText?.includes('HTTP 503'), `${sample.id}: rendered status must explain the controlled HTTP failure`);
  assert(failed.button && !failed.button.disabled);
  await ui.rerender();
  if (isPin) {
    const restoredReceipt = await ui.leavePin('failed', failedReceipt.host);
    assert(restoredReceipt.statusText?.includes('HTTP 503'), 'Pin lost the original error after replacing the card');
    await ui.ready();
  }
  const restoredFailure = await ui.state('failed', isPin ? null : failed.host);
  assert(restoredFailure.statusText?.includes('HTTP 503'), `${sample.id}: retry lost the failure reason after rerender`);
  await checkDb(root, rootId, names, initial);
  await checkRequests(root, requests);
  const first = await attempt(ui, 2, 'failed', 'saved', false);
  names = await verifySave(host, root, rootId, sample, names).catch(async error => {
    const facts = await diagnoseEnrichment(host, context, sample).catch(() => ({ diagnosticsUnavailable: true }));
    throw Error(`${error.message}; ${JSON.stringify(facts)}`);
  });
  const saved = await checkDb(root, rootId, names, initial + 1);
  const asset = saved.find(row => row.source_url === sample.page).asset_id;
  const savedReceipt = isPin ? await ui.leavePin('saved') : null;
  await ui.rerender();
  if (savedReceipt) {
    await ui.leavePin('saved', savedReceipt.host);
    await ui.ready();
  }
  await ui.state('saved', isPin ? null : first.host);
  const terminalTrace = await ui.trace();
  await pressDisabled(ui, 'saved');
  await delay(250);
  assert.deepEqual((await ui.trace()).jobs, terminalTrace.jobs, 'blocked repeat changed the saved request');
  await ui.state('saved');
  await checkRequests(root, requests);
  const results = traceShape(terminalTrace, ['failed', 'saved']);
  assert.equal(results[0].code, 'sniffer_unavailable');
  assert.equal(results.at(-1).asset, asset);

  // A new renderer document cannot reuse page-local locked state. Its real HTTP 200 must dedupe in Rust.
  await reload();
  const fresh = await deterministicUi(remote, sample);
  await fresh.ready();
  await attempt(fresh, 3, 'idle', 'duplicate', false);
  if (isPin) await fresh.leavePin('duplicate');
  const [duplicate] = traceShape(await fresh.trace(), ['duplicate']);
  assert.equal(duplicate.asset, asset);
  assert.deepEqual(await checkDb(root, rootId, names, initial + 1), saved);
  await checkRequests(root, requests);
  assert.equal(blockedPresses, 5);
  console.log(JSON.stringify({ site: sample.id, requests: 3, blockedPresses,
    trustedCdpClicks: terminalTrace.clicks + (await fresh.trace()).clicks,
    savingRerender: true, savedRerender: true, failedRetry: true, failedHttpStatus: 503,
    noPublicationOnFailure: true, pinOffHover: isPin, newDocumentDuplicate: true,
    sqlite: { asset, rows: initial + 1, source: sample.page }, fixtureTimingsMs: timings }));
  return names;
}
