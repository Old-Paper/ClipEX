// 职责：以真实 Rclone 和 Release WebView2 执行隔离的 Stage B 验收。
// 输入：PowerShell 二次核验的可执行文件、批准哈希、独立 TEMP 根和可选截图路径。
// 输出：健康转换、实际冲突/处置、精确文件哈希、SQLite、可见卡片及清理证据。
import assert from 'node:assert/strict';
import { lstat, readFile, readdir, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, join, resolve as absolute } from 'node:path';
import { invoke } from './phase4-ui.mjs';
import { withRelease } from './stage-b-runtime.mjs';
import { assertConflicts, assertFiles, assertLibrary, fileMap, fixtureIdentity, install, locations, markerPath, variants } from './stage-b-evidence.mjs';
import { health, narrowProof, openSettings, prepare, resolve, runOrdinary, trustedControls, visibleCards, waitRows } from './stage-b-ui.mjs';

const [root, launcher, release, hash, rclone, screenshot] = process.argv.slice(2);
for (const file of [root, launcher, release, rclone, ...(screenshot ? [screenshot] : [])]) assert(isAbsolute(file));
assert(/^[a-f\d]{64}$/i.test(hash));
assert(process.platform === 'win32', 'Stage B Release uses Windows WebView2');
assert.equal(root, absolute(root), 'requires an absolute normalized fixture path');
assert.equal(dirname(root).toLowerCase(), absolute(tmpdir()).toLowerCase(), 'fixture must be directly under TEMP');
assert(/^clipex-step11a-[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/.test(basename(root)), 'fixture UUID directory required');

const privateSync = join(root, 'data', 'sync', 'rclone');
const healthValue = page => invoke(page, 'get_bisync_health');
const conflicts = page => invoke(page, 'list_sync_media_conflicts');
const assertHealth = async (page, state) => {
  const report = await healthValue(page);
  assert.equal(report.state, state, JSON.stringify({ state: report.state, reason: report.reason }));
  assert.equal(typeof report.confirmation, state === 'ready' ? 'object' : 'string');
  if (state === 'ready') assert.equal(report.confirmation, null);
  return report.reason;
};

async function verifyBlockedOrdinary(page, dirs, state) {
  const pathHash = async dir => fileMap(dir).catch(error => {
    if (error.code !== 'ENOENT' || dir !== privateSync) throw error;
    return null;
  });
  const snapshots = () => Promise.all([dirs.exchange, dirs.alias, dirs.library, privateSync].map(pathHash));
  const before = await snapshots();
  const statusBefore = await invoke(page, 'get_sync_status');
  // Deliberately bypass the disabled button: the normal desktop IPC itself must reject unsafe ordinary bisync.
  const result = await page.eval(async () => {
    try {
      await window.__TAURI_INTERNALS__.invoke('trigger_sync', { action: 'bisync' });
      return { success: true };
    } catch (error) {
      return { success: false, code: error?.code, message: error?.message };
    }
  });
  assert.equal(result.success, false, 'ordinary bisync ran without healthy listings');
  assert.equal(result.code, state, JSON.stringify(result));
  assert.equal((await invoke(page, 'get_sync_status')).last_sync_at, statusBefore.last_sync_at);
  assert.deepEqual(await snapshots(), before, 'blocked ordinary bisync changed fixture bytes');
  await assertHealth(page, state);
  return result.code;
}

async function listingPair() {
  const names = (await readdir(privateSync, { withFileTypes: true }))
    .filter(item => item.isDirectory() && /^bisync-00400000-[\da-f-]+$/.test(item.name)).map(item => item.name);
  assert.equal(names.length, 1);
  const dir = join(privateSync, names[0]);
  const files = await readdir(dir);
  const first = files.filter(file => file.endsWith('.path1.lst'));
  assert.equal(first.length, 1);
  const stem = first[0].slice(0, -'.path1.lst'.length);
  assert(stem.length && files.includes(`${stem}.path2.lst`));
  assert(!files.includes(`${stem}.lck`) && !files.some(file => file.endsWith('.lst-err')));
  const listings = await Promise.all([1, 2].map(i => readFile(join(dir, `${stem}.path${i}.lst`), 'utf8')));
  assert(listings.every(listing => listing.includes('seed-00.wav') && listing.includes('keep-both.wav')));
  return join(dir, `${stem}.lck`);
}

async function initial(page, dirs) {
  const seed = Object.fromEntries([...Array.from({ length: 8 }, (_, i) => [`samples/seed-0${i}.wav`, i + 1]),
    ...variants.map(({ path }, i) => [path, i + 11])]);
  await install(dirs.exchange, seed);
  await openSettings(page);
  await health(page, 'needs_init');
  const initReason = await assertHealth(page, 'needs_init');
  const initBlocked = await verifyBlockedOrdinary(page, dirs, 'needs_init');
  const initWarning = await prepare(page, 'initialize', async () => {
    await assertHealth(page, 'needs_init');
    await assertFiles(dirs.exchange, seed);
    await assertFiles(dirs.alias, {});
  });
  await assertHealth(page, 'ready');
  await assertFiles(dirs.exchange, seed);
  await assertFiles(dirs.remote, seed);
  await listingPair();
  await assertFiles(dirs.library, {});
  console.log(`initialized=${Object.keys(seed).length} init_reason=${initReason}`);
  return { seed, initReason, initBlocked, initWarning };
}

async function ordinary(page, dirs, seed) {
  const local = { 'samples/one-way-local.wav': 21 };
  const remote = { 'samples/one-way-remote.wav': 22 };
  await install(dirs.exchange, local);
  await install(dirs.remote, remote);
  await assertFiles(dirs.exchange, { ...seed, ...local });
  await assertFiles(dirs.remote, { ...seed, ...remote });
  await runOrdinary(page, 'bidirectional convergence');
  const versions = { ...seed, ...local, ...remote };
  await assertFiles(dirs.exchange, versions);
  const files = await assertFiles(dirs.remote, versions);
  await waitRows(page, 0);
  assert.deepEqual(await conflicts(page), []);
  await assertFiles(dirs.library, {});
  console.log('ordinary_both_directions=true');
  return { versions, added: Object.fromEntries(Object.keys({ ...local, ...remote }).map(path => [path, files[path]])) };
}

async function induce(page, dirs, baseline) {
  await assertFiles(dirs.exchange, baseline);
  await assertFiles(dirs.remote, baseline);
  const local = Object.fromEntries(variants.map(({ path }, i) => [path, i + 31]));
  const remote = Object.fromEntries(variants.map(({ path }, i) => [path, i + 41]));
  await install(dirs.exchange, local, { independentWrite: true });
  await install(dirs.remote, remote, { independentWrite: true });
  await assertFiles(dirs.exchange, { ...baseline, ...local });
  await assertFiles(dirs.remote, { ...baseline, ...remote });
  assert.deepEqual(await conflicts(page), []); // Original basenames alone are not conflicts.
  await runOrdinary(page, 'detects divergent media');
  const paths = await waitRows(page, variants.length);
  assert.deepEqual(paths.toSorted(), variants.map(item => item.path).toSorted());
  const items = await conflicts(page);
  const pending = await assertConflicts(dirs, baseline, variants, items, local, remote);
  await assertFiles(dirs.library, {});
  console.log(`real_media_conflicts=${items.length}`);
  return { paths, pending, items, local, remote };
}

async function decisions(page, dirs, rootId, fixture) {
  const { pending, items, local, remote } = fixture;
  const chosen = {};
  const evidence = [];
  for (const [idx, spec] of variants.entries()) {
    const item = items.find(conflict => conflict.relative_path === spec.path);
    if (spec.action === 'keep-remote') {
      // Explicitly replacing an existing mounted copy is allowed only for the exact Path1 bytes.
      await install(dirs.library, { [spec.path]: local[spec.path] });
      chosen[spec.path] = local[spec.path];
    }
    const warning = await resolve(page, spec, rootId, variants.length - idx, async () => {
      await assertFiles(dirs.exchange, pending);
      await assertFiles(dirs.remote, pending);
      await assertFiles(dirs.library, chosen);
    });
    delete pending[markerPath(spec.path, item.local_name)];
    delete pending[markerPath(spec.path, item.remote_name)];
    const next = { [spec.path]: spec.action === 'keep-remote' ? remote[spec.path] : local[spec.path] };
    if (spec.action === 'keep-both') {
      next[spec.path.replace(/\.wav$/, `.clipex-kept-remote-${item.id.slice(0, 12)}.wav`)] = remote[spec.path];
    }
    Object.assign(pending, next);
    Object.assign(chosen, next);
    await assertFiles(dirs.exchange, pending);
    await assertFiles(dirs.remote, pending);
    const stillPending = await conflicts(page);
    assert.deepEqual(stillPending.map(row => row.id).toSorted(), items.filter(row => !(row.relative_path in chosen)).map(row => row.id).toSorted());
    const { paths, sqliteRows, cardRows } = await assertLibrary(page, dirs, rootId, chosen);
    evidence.push({ action: spec.action, source: spec.path, outputs: paths.filter(item => item.name in next), sqliteRows, cardRows, warning });
    console.log(`resolved=${spec.action} sqlite_rows=${sqliteRows} card_rows=${cardRows}`);
  }
  return { chosen, evidence };
}

async function recover(page, dirs, versions) {
  const marker = await listingPair();
  const interrupted = 'Stage B simulated interrupted bisync\n';
  await writeFile(marker, interrupted, { flag: 'wx' });
  await page.click('[data-testid="bisync-health-refresh"]');
  await health(page, 'needs_recovery');
  const recoveryReason = await assertHealth(page, 'needs_recovery');
  const recoveryBlocked = await verifyBlockedOrdinary(page, dirs, 'needs_recovery');
  const recoveryWarning = await prepare(page, 'recover', async () => {
    assert((await lstat(marker)).isFile());
    await assertHealth(page, 'needs_recovery');
    await assertFiles(dirs.exchange, versions);
    await assertFiles(dirs.remote, versions);
  });
  await assertHealth(page, 'ready');
  await listingPair();
  await assert.rejects(lstat(marker), { code: 'ENOENT' });
  const lockName = marker.split('\\').at(-1);
  const archives = (await readdir(privateSync)).filter(name => /^bisync-archive-[\da-f-]+$/.test(name));
  const saved = await Promise.all(archives.map(dir => readFile(join(privateSync, dir, 'previous', lockName), 'utf8')
    .catch(error => { if (error.code !== 'ENOENT') throw error; return null; })));
  assert.deepEqual(saved.filter(Boolean), [interrupted], 'recovery should archive the interrupted lock, not remove it');
  await runOrdinary(page, 'healthy no-change pass after recovery');
  await assertFiles(dirs.exchange, versions);
  await assertFiles(dirs.remote, versions);
  await waitRows(page, 0);
  console.log(`recovered=true recovery_reason=${recoveryReason}`);
  return { recoveryReason, recoveryBlocked, recoveryWarning };
}

async function exercise(page, context) {
  const dirs = locations(context.root);
  const rootId = await fixtureIdentity(page, context.root, dirs);
  const { seed, initReason, initBlocked, initWarning } = await initial(page, dirs);
  const { versions, added } = await ordinary(page, dirs, seed);
  const fixture = await induce(page, dirs, versions);
  const narrow = await narrowProof(page, screenshot, fixture.paths.indexOf(variants[0].path), rootId);
  const { chosen, evidence } = await decisions(page, dirs, rootId, fixture);
  const recovery = await recover(page, dirs, fixture.pending);
  const final = await assertLibrary(page, dirs, rootId, chosen);
  const shown = await visibleCards(page, final.paths);
  const events = await trustedControls(page);
  return { initialization: { reason: initReason, ordinaryBlocked: initBlocked, warning: initWarning, mediaCount: Object.keys(seed).length }, ordinary: added,
    conflicts: fixture.items, narrow, resolutions: evidence, ...recovery, ...final, visibleCards: shown.length, trustedControls: events.length };
}

try {
  const result = await withRelease({ root, launcher, release, hash, rclone }, exercise);
  console.log(`stage_b_evidence=${JSON.stringify(result)}`);
} catch (error) {
  console.error(error);
  process.exitCode = 1;
}
