// 职责：经真实 Release 界面验证 Pixabay 预附证书、分类记忆及未分类拖拽整理。
// 输入：已校验的临时 Release 副本、PowerShell 路径、预期 SHA-256 与字节数。
// 输出：按内容类别核对的归档和元数据证据、分屏尺寸、计数与四类诊断数。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile, readdir, unlink } from 'node:fs/promises';
import { join, normalize, relative } from 'node:path';
import { snapshot, until } from './smoke-step12d-cdp.mjs';
import { mediaPaths, mock, music, repeatPath, sfx } from './smoke-step12e-mock.mjs';
import { allocateCdpPorts, attach, listFiles, startJob } from './smoke-step12e-runtime.mjs';
import { moveByDnD } from './smoke-step12e-drag.mjs';

const [root, launcher, hash, releaseBytes] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash) && /^\d+$/.test(releaseBytes), 'Run scripts/smoke-step12e.ps1');
assert.equal(process.env.CLIPEX_MEDIA_SMOKE_ROOT, root);
const library = join(root, 'PaperLib');
const downloads = join(root, 'Downloads');
const stage = join(root, 'stage-temp', 'clipex_portal_stage');
const sfxFolder = '音效', musicFolder = '音乐', inboxFolder = '未分类';
const portalTab = '[data-workspace-online="pixabay"]';
const row = '[data-portal-download]';
const countSelector = '[data-inbox-count]';
const paneSelector = '[data-inbox-pane]';
const names = { 'first-sfx': '离线音效一', 'repeat-sfx': '离线音效二', 'first-music': '离线音乐' };
const firstRouteText = (kind) => `首次下载「${kind}」· 未选文件夹将存入「未分类」，选择后同类将自动记忆`;
const invoke = (page, command, payload = {}) => page.eval((name, args) => window.__TAURI_INTERNALS__.invoke(name, args), command, payload);
const exists = (page, sel) => page.wait(sel, (selector) => !!document.querySelector(selector), sel);
const gone = (page, sel) => page.wait(`removed ${sel}`, (selector) => !document.querySelector(selector), sel);
const text = (page, sel) => page.eval((selector) => document.querySelector(selector)?.textContent.trim(), sel);
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');

async function setup(host) {
  await host.wait('Tauri main renderer initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
  await host.click('[aria-label="设置"]');
  await host.click('#settings-tab-performance');
  const checkbox = '#settings-panel-performance input[type="checkbox"]';
  await exists(host, checkbox);
  if (await host.eval((sel) => document.querySelector(sel).checked, checkbox)) await host.click(checkbox);
  await host.click('#settings-panel-performance button[type="submit"]');
  await gone(host, 'dialog[open]');
  assert.equal((await invoke(host, 'get_settings')).close_to_tray, false);
  assert.deepEqual(await invoke(host, 'list_roots'), [], 'test did not start with an isolated empty library');
  const { root_id } = await invoke(host, 'add_root', { path: library });
  assert.match(root_id, /^[a-f0-9-]{36}$/i);
  return root_id;
}

async function expectRoute(host, kind, route) {
  await exists(host, `${row}[data-portal-kind="${kind}"] [data-portal-route="${route}"]`);
  assert.equal(await host.eval((sel) => document.querySelectorAll(sel).length, row), 1);
  return text(host, `${row} [data-portal-route="${route}"]`);
}

async function expectAttachedCertificate(host, portal, site, sample) {
  const badge = '[data-portal-certificate="attached"]';
  await exists(host, badge);
  assert.equal(await text(host, badge), '已预附证书');
  const timing = await portal.eval(() => ({
    elapsed: window.fixtureCertificateShownTime - window.fixtureMediaClickTime,
    certClicks: window.fixtureClicks.filter(([id]) => id === 'license-certificate').length,
    label: document.querySelector('#license-certificate')?.textContent,
    declaredEndpoint: document.querySelector('#license-certificate')?.dataset.href,
    faults: window.fixtureFaults,
  }));
  assert(timing.elapsed >= 290, `${sample.id}: certificate control mounted too early`);
  assert.equal(timing.label, 'Download Certificate');
  assert.equal(timing.declaredEndpoint, `${site.origin}${sample.certPath}`);
  assert.equal(timing.certClicks, 0, `${sample.id}: declared endpoint should not require a certificate button click`);
  assert.deepEqual(timing.faults, []);
  assert.equal(site.count(sample.certPath), 1, `${sample.id}: expected exactly one certificate response without a test click`);
  for (const tag of sample.tags) await exists(host, `[data-portal-tag="${tag}"]`);
  return timing;
}

async function verifyArchive(host, site, key, folder, enter = false) {
  await host.write('[data-portal-stem]', names[key]);
  await host.wait('entered archive filename', (name) => document.querySelector('[data-portal-stem]')?.value === name, names[key]);
  if (enter) await host.enter();
  else await host.click('[data-portal-archive]');
  await gone(host, row);
  const filename = `${names[key]}.mp3`;
  const bytes = await readFile(join(library, folder, filename));
  assert.deepEqual(bytes, site.media[key], `${key}: published file differs from local fixture`);
  assert.equal(site.count(mediaPaths[key]), 1, `${key}: expected one download request`);
  return { path: `${folder}/${filename}`, sha256: digest(bytes) };
}

async function cardId(host, name, scope = '') {
  return host.wait(`indexed card ${name} (${scope || 'library'})`, (expected, prefix) => {
    const cards = [...document.querySelectorAll(`${prefix} [data-asset-id]`.trim())];
    return cards.find((item) => item.textContent.includes(expected))?.dataset.assetId;
  }, name, scope);
}

async function metadata(host, assetId, sample, path) {
  const [detail, rights] = await Promise.all([
    invoke(host, 'get_asset_detail', { assetId }), invoke(host, 'get_asset_rights', { assetId }),
  ]);
  assert.equal(detail.abs_path && normalize(detail.abs_path).toLowerCase(), normalize(path).toLowerCase());
  const tags = detail.tags.map((tag) => tag.toLowerCase());
  for (const tag of sample.tags) assert(tags.includes(tag.toLowerCase()), `missing webpage tag ${tag}`);
  assert.equal(rights.source_platform.toLowerCase(), 'pixabay');
  assert.equal(rights.source_asset_id, sample.id);
  assert.equal(rights.author_name, sample.author);
  assert.equal(rights.license_status, 'royalty_free');
  assert.match(rights.source_url, new RegExp(`${sample.path}$`));
  assert.equal(rights.certificate_text, sample.certificate);
  assert(rights.certificate_saved_at > 0, 'certificate timestamp was not stored');
  return { assetId, path: relative(library, path), tags: detail.tags, rights };
}

async function expectCount(host, count) {
  await host.wait(`inbox count ${count}`, (sel, expected) => document.querySelector(sel)?.textContent.trim() === expected,
    countSelector, String(count));
}

async function resizePane(host) {
  const measure = () => host.eval((pane) => {
    const item = document.querySelector(pane);
    return item?.getBoundingClientRect().width;
  }, paneSelector);
  const before = await measure();
  const point = await host.wait('visible inbox splitter', () => {
    const item = document.querySelector('[data-inbox-resizer]');
    if (!item) return false;
    const { x, y, width, height } = item.getBoundingClientRect();
    return width > 0 && height > 0 && { x: x + width / 2, y: y + height / 2 };
  });
  const { x, y } = point;
  const dragX = x - 96;
  await host.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
  try {
    for (const step of [24, 48, 72, 96]) {
      await host.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x - step, y, button: 'left', buttons: 1 });
    }
  } finally {
    await host.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: dragX, y, button: 'left', buttons: 0, clickCount: 1 });
  }
  const after = await until('split width changed from pointer drag', async () => {
    const width = await measure();
    return Math.abs(width - before) >= 20 ? width : false;
  });
  return { before, after };
}

const [hostPort, portalPort] = await allocateCdpPorts();
const site = await mock(root);
const start = { root, launcher, hash, hostPort, portalPort, mockUrl: `${site.origin}${sfx.path}` };
const browserPids = [];
const reports = {};
let job, main, browser, failure, evidence;
try {
  assert.equal(new Set([hostPort, portalPort, site.port]).size, 3);
  const openMain = (appPid, label) => attach({ root, launcher, appPid, port: hostPort, label,
    allowedOrigins: ['http://tauri.localhost', 'https://tauri.localhost', 'http://asset.localhost', 'http://ipc.localhost',
      'https://asset.localhost', 'https://ipc.localhost'], target: ({ url }) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(url) });
  job = startJob(start);
  main = await openMain(await job.ready(), 'setup host');
  browserPids.push(main.pid);
  const rootId = await setup(main.page);
  reports.setup = await main.report();
  main.page.close();
  main = undefined;
  const setupJob = job;
  job = undefined;
  await setupJob.stop(browserPids.splice(0));
  await unlink(join(root, 'stop-job'));

  job = startJob(start);
  const appPid = await job.ready();
  main = await openMain(appPid, 'main host');
  browserPids.push(main.pid);
  const host = main.page;
  const rootTab = `[data-workspace-root="${rootId}"]`;
  await exists(host, `${rootTab}[aria-pressed="true"]`);
  assert.equal(site.replies.length, 0, 'cold start contacted Mock before opening portal');
  await host.click(portalTab);
  for (const selector of ['[data-portal-web-tags]', '[data-portal-certificates]']) {
    await host.wait(`enabled ${selector}`, (sel) => document.querySelector(sel)?.checked === true, selector);
  }
  browser = await attach({ root, launcher, appPid, port: portalPort, label: 'Pixabay Mock', allowedOrigins: [site.origin],
    target: ({ url }) => url === start.mockUrl });
  browserPids.push(browser.pid);
  assert.notEqual(browser.pid, main.pid);
  const portal = browser.page;
  await portal.wait('fixture media and event observer ready', () => !!document.querySelector('#media') && Array.isArray(window.fixtureClicks));
  assert.deepEqual(await portal.eval(() => [typeof window.__TAURI__, typeof window.__TAURI_INTERNALS__]), ['undefined', 'undefined']);
  assert.equal(await portal.eval(() => !!document.querySelector('#license-certificate')), false);

  await portal.clickMock('#media');
  const firstRoute = await expectRoute(host, 'sfx', 'inbox');
  assert.equal(firstRoute, firstRouteText(sfxFolder));
  const sfxCertificateTiming = await expectAttachedCertificate(host, portal, site, sfx);
  await host.click(`${row} details > summary`);
  const previewAuthor = await host.eval(() => document.querySelector('[data-portal-author]')?.value);
  assert.equal(previewAuthor, sfx.author);
  await host.click(`${row} details > summary`);
  await host.click('[data-portal-destination]');
  await host.click(`[data-portal-folder="${sfxFolder}"]`);
  const explicit = await expectRoute(host, 'sfx', 'explicit');
  const firstSfx = await verifyArchive(host, site, 'first-sfx', sfxFolder);
  assert.deepEqual(await invoke(host, 'portal_directory_memory', { rootId }), [{ kind: 'sfx', rel_dir: sfxFolder }]);
  reports.sfx = await browser.report();

  await portal.fixtureVisit(`${site.origin}${repeatPath}`);
  await portal.clickMock('#media');
  const remembered = await expectRoute(host, 'sfx', 'remembered');
  assert.match(await text(host, '[data-portal-destination]'), /音效/);
  const secondSfx = await verifyArchive(host, site, 'repeat-sfx', sfxFolder, true);
  reports.repeat = await browser.report();

  await portal.fixtureVisit(`${site.origin}${music.path}`);
  await portal.clickMock('#media');
  const musicRoute = await expectRoute(host, 'music', 'inbox');
  assert.equal(musicRoute, firstRouteText(musicFolder));
  const musicCertificateTiming = await expectAttachedCertificate(host, portal, site, music);
  const firstMusic = await verifyArchive(host, site, 'first-music', inboxFolder);
  assert.deepEqual(await invoke(host, 'portal_directory_memory', { rootId }), [{ kind: 'sfx', rel_dir: sfxFolder }]);
  reports.music = await browser.report();
  for (const path of [sfx.path, repeatPath, music.path]) assert(site.count(path) >= 1, `missing page response: ${path}`);
  assert(site.replies.every(({ status }) => status === 200 || status === 204), 'unexpected Mock response');

  await host.click(rootTab);
  const sfxId = await cardId(host, names['first-sfx']);
  const sfxMetadata = await metadata(host, sfxId, sfx, join(library, firstSfx.path));
  await expectCount(host, 1);
  await host.click('[data-inbox-toggle]');
  await exists(host, paneSelector);
  const split = await resizePane(host);
  const musicId = await cardId(host, names['first-music'], paneSelector);
  const before = await metadata(host, musicId, music, join(library, firstMusic.path));
  await host.click(`[data-inbox-drop-folder="${musicFolder}"]`);
  const sourceCard = `${paneSelector} [data-asset-id="${musicId}"]`;
  const destinationGrid = `[data-inbox-main-drop-target][data-inbox-drop-folder="${musicFolder}"]`;
  const drag = await moveByDnD(host, sourceCard, destinationGrid, `移动到 ${musicFolder}`);
  await gone(host, sourceCard);
  await expectCount(host, 0);
  const afterPath = join(library, musicFolder, `${names['first-music']}.mp3`);
  const after = await metadata(host, musicId, music, afterPath);
  assert.deepEqual(after.tags, before.tags);
  assert.deepEqual(after.rights, before.rights);
  await host.click('[data-inbox-toggle]');
  await gone(host, paneSelector);
  await host.click('[data-inbox-toggle]');
  await exists(host, paneSelector);
  await expectCount(host, 0);
  assert.deepEqual(await readFile(afterPath), site.media['first-music']);
  assert.deepEqual((await listFiles(library)).sort(), [join(library, firstSfx.path), join(library, secondSfx.path), afterPath].sort(),
    'unexpected library files, including stray .txt or stale inbox payload');
  assert.deepEqual(await readdir(downloads), []);
  await until('private download staging released all payloads', async () => (await listFiles(stage)).length === 0);
  reports.host = await main.report();
  evidence = { result: 'PASS', release_sha256: hash, release_bytes: Number(releaseBytes), appPid,
    hostPid: main.pid, portalPid: browser.pid, routes: { firstRoute, explicit, remembered, musicRoute },
    archives: [firstSfx, secondSfx, firstMusic], sfxMetadata, musicBefore: before, musicAfter: after,
    certificateTiming: { sfx: sfxCertificateTiming, music: musicCertificateTiming }, split, drag,
    inboxCount: [1, 0], diagnostics: reports,
    txtInLibrary: 0, isolatedDownloads: 0, stagedPayloads: 0, mockReplies: site.replies };
} catch (error) {
  if (main) console.error('Host snapshot:', await snapshot(main.page).catch(() => ({})), 'Host faults:', main.page.faults);
  if (browser) {
    const fixtureSnapshot = () => {
      const button = document.querySelector('#license-certificate');
      return {
        href: document.location.href, mediaHref: document.querySelector('#media')?.href ?? null,
        fixtureClicks: window.fixtureClicks ?? null, fixtureFaults: window.fixtureFaults ?? null,
        mediaClickTime: window.fixtureMediaClickTime ?? null,
        certificateShownTime: window.fixtureCertificateShownTime ?? null,
        certificateButton: button ? { text: button.textContent, disabled: button.disabled,
          visible: button.checkVisibility({ checkVisibilityCSS: true, checkOpacity: true }),
          display: getComputedStyle(button).display, visibility: getComputedStyle(button).visibility } : null,
        documentVisibility: document.visibilityState,
        userActivation: { isActive: navigator.userActivation?.isActive, hasBeenActive: navigator.userActivation?.hasBeenActive },
      };
    };
    const state = await browser.page.send('Runtime.evaluate', {
      expression: `(${fixtureSnapshot})()`, returnByValue: true, userGesture: false,
    }).then((response) => response.result?.value ?? response.exceptionDetails)
      .catch((error) => ({ diagnosticError: String(error) }));
    console.error('Pixabay Mock snapshot:', JSON.stringify(state), 'Pixabay Mock faults:', browser.page.faults);
  }
  console.error('Mock replies:', site.replies);
  failure = error;
} finally {
  browser?.page.close();
  main?.page.close();
  try { await job?.stop(browserPids); }
  catch (error) { failure = failure ? new AggregateError([failure, error], 'Smoke and Job cleanup failed') : error; }
  finally { await site.close(); }
}
if (failure) throw failure;
console.log(JSON.stringify(evidence));
