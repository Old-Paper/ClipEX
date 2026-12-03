// 职责：验证 STEP 12-D 真实 Release 的离线素材网、归档、休眠与安全隔离。
// 输入：隔离的测试根、PowerShell Job 启动器与已验 SHA-256。
// 输出：可复现的两个 WebView2 CDP 会话断言和可机器读取的成功证据。
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { readFile, readdir, unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { browserPid, listing, pageSession, pidAlive, snapshot, until } from './smoke-step12d-cdp.mjs';
import { adPath, author, certificate, certPath, listen, mediaPath, mock, pagePath, silentPath, tags }
  from './smoke-step12d-mock.mjs';

const [root, launcher, hash] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash), 'Run scripts/smoke-step12d.ps1.');
const paperLib = join(root, 'PaperLib');
const downloads = join(root, 'Downloads');
const stage = join(root, 'stage-temp', 'clipex_portal_stage');
const archiveStem = '电影转场呼啸', inbox = join(paperLib, '未分类');
const extraTag = '离线验收';
const row = '[data-portal-download]';
const drawer = '[data-portal-drawer]';
const mode = '[data-portal-mode]';

async function ports() {
  const first = createServer();
  const second = createServer();
  try { return [await listen(first), await listen(second)]; }
  finally { first.close(); second.close(); }
}

function startJob(hostPort, portalPort, url) {
  const script = fileURLToPath(new URL('./smoke-step12d.ps1', import.meta.url));
  const env = { ...process.env };
  // Do not inherit loader or user-supplied network/profile overrides from the invoking shell.
  for (const key of Object.keys(env)) {
    if (/^(WEBVIEW2_|CLIPEX_|(?:HTTP|HTTPS|ALL|NO)_PROXY$|(?:LOCAL)?APPDATA$)/i.test(key)) delete env[key];
  }
  Object.assign(env, {
    CLIPEX_MEDIA_SMOKE_ROOT: root,
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    LOCALAPPDATA: join(root, 'local'),
    APPDATA: join(root, 'roaming'),
    CLIPEX_PORTAL_SMOKE_URL: url,
    CLIPEX_HOST_SMOKE_CDP: String(hostPort),
    CLIPEX_PORTAL_SMOKE_CDP: String(portalPort),
  });
  const job = spawn(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
    '-File', script, '-JobChild', '-ExpectedSha256', hash], { env, windowsHide: true });
  let stdout = '';
  let stderr = '';
  job.stdout.setEncoding('utf8').on('data', (chunk) => { stdout += chunk; });
  job.stderr.setEncoding('utf8').on('data', (chunk) => { stderr += chunk; });
  let error;
  let exited = false;
  const done = new Promise((resolve) => {
    job.once('error', (fault) => { error = fault; });
    job.once('close', (code) => { exited = true; resolve(code); });
  });
  return {
    ready: () => until('Job-assigned ClipEX PID', () => {
      if (exited) throw Error(stderr || String(error ?? stdout));
      return Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || false;
    }),
    async stop() {
      let code;
      try {
        await writeFile(join(root, 'stop-job'), 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(20000, null, { ref: false })]);
      } finally {
        if (!exited) job.kill(); // Job close still kills its assigned tree if the controller fails.
      }
      if (!exited) await done;
      if (stdout.trim()) console.log(stdout.trim());
      assert.equal(code, 0, stderr || String(error ?? 'Job controller did not shut down cleanly'));
      assert.match(stdout, /^JOB_REMAINING=0\s*$/m);
      assert.match(stdout, /^FORCED_CLEANUP=0\s*$/m, 'isolated ClipEX needed forced tree termination');
      assert.match(stdout, /^APP_EXIT=0\s*$/m, 'isolated ClipEX did not exit cleanly');
    },
  };
}

const invoke = (page, command, payload = {}) => page.eval((name, args) => window.__TAURI_INTERNALS__.invoke(name, args), command, payload);
const exists = (page, label, selector) => page.wait(label, (sel) => !!document.querySelector(sel), selector);
const gone = (page, label, selector) => page.wait(label, (sel) => !document.querySelector(sel), selector);
const rows = (page) => page.eval((sel) => document.querySelectorAll(sel).length, row);
const hostTab = '[data-workspace-root]';
const portalTab = '[data-workspace-online="pixabay"]';
const viewport = '[data-portal-native-viewport]';
const nativeWidth = (portal) => portal.eval(() => window.innerWidth);
const hostWidth = (host) => host.eval((sel) => document.querySelector(sel).getBoundingClientRect().width, viewport);

const emptyDownloads = async () => assert.deepEqual(await readdir(downloads), [], 'isolated Downloads was touched');

async function stagedFiles(path = stage) {
  const entries = await readdir(path, { withFileTypes: true }).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  });
  const files = await Promise.all(entries.map((entry) => {
    const child = join(path, entry.name);
    return entry.isDirectory() ? stagedFiles(child) : child;
  }));
  return files.flat();
}

async function setup(host) {
  await host.wait('built Tauri UI initialized', () => !!window.__TAURI_INTERNALS__?.invoke);
  const settings = await invoke(host, 'get_settings');
  await invoke(host, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  const roots = await invoke(host, 'list_roots');
  assert.deepEqual(roots, [], 'test unexpectedly opened a non-empty library');
  const mounted = await invoke(host, 'add_root', { path: paperLib });
  assert.match(mounted.root_id, /^[a-f0-9-]{36}$/i);
}

async function verifyPrivilege(portal) {
  const privilege = await portal.eval(() => ({
    global: typeof window.__TAURI__, internals: typeof window.__TAURI_INTERNALS__,
    nativePost: typeof window.chrome?.webview?.postMessage,
  }));
  assert.equal(privilege.global, 'undefined');
  assert.equal(privilege.internals, 'undefined');
  return privilege;
}

async function verifyArchive(host, portal, site, wide) {
  const beforeHost = await hostWidth(host);
  await portal.clickMock('#media');
  await exists(host, 'automatic download drawer', drawer);
  await exists(host, 'first download queue row', row);
  assert.equal(await rows(host), 1);
  assert.equal(site.requests.get(mediaPath), 1);
  await until('first download is staged outside Downloads', async () => (await stagedFiles()).length > 0);
  await emptyDownloads();
  await until('drawer shrinks native WebView', async () => (await nativeWidth(portal)) < wide - 100);
  const narrow = await nativeWidth(portal);
  assert((await hostWidth(host)) < beforeHost - 100, 'drawer did not resize host viewport');
  await host.wait('clean media name and page tag chips', (name, expected) => {
    const field = document.querySelector('[data-portal-stem]');
    return field?.value === name && expected.every((tag) => [...document.querySelectorAll('[data-portal-tag]')]
      .some((chip) => chip.dataset.portalTag.toLowerCase() === tag.toLowerCase()));
  }, 'cinematic-whoosh', tags);
  assert.equal(await host.eval(() => !!document.querySelector('[data-portal-tag="Sound Effect" i]')), false);
  // One attachment gesture per document leaves the repeated-download guard enabled.
  await portal.fixtureVisit(`${site.url}?step=certificate`);
  await portal.clickMock('#certificate');
  await exists(host, 'certificate attached badge', '[data-portal-certificate="attached"]');
  assert.equal(site.requests.get(certPath), 1);
  assert.equal(await rows(host), 1, 'matching certificate created another queue row');
  await emptyDownloads();

  const pageTag = tags[0];
  await host.click(`[data-portal-tag="${pageTag}" i]`);
  await host.click(`[data-portal-tag-suggestion="${pageTag}" i]`);
  await exists(host, 'reselected suggested page tag', `[data-portal-tag="${pageTag}" i]`);
  await host.write('[data-portal-stem]', archiveStem);
  await host.write('[data-portal-tag-input]', extraTag);
  await host.enter();
  await exists(host, 'extra manually entered tag chip', `[data-portal-tag="${extraTag}"]`);
  await host.eval(() => document.querySelector('[data-portal-stem]').focus());
  await host.enter();
  await gone(host, 'Enter archives the edited item', row);
  await gone(host, 'archive collapses the drawer', drawer);
  await until('archive immediately restores native viewport width', async () => (await nativeWidth(portal)) === wide);
  const archived = await until('edited MP3 exists in the inbox', () => readFile(join(inbox, `${archiveStem}.mp3`)));
  assert.deepEqual(archived, await readFile(join(root, 'fixture.mp3')), 'archived MP3 bytes differ');
  return { nativeWide: wide, nativeNarrow: narrow, nativeRestored: await nativeWidth(portal), bytes: archived.length };
}

async function verifyInspector(host, site) {
  await host.click(hostTab);
  const card = await host.wait('newly filed item appears without manual rescan', (name) => {
    const item = [...document.querySelectorAll('[data-asset-id]')].find((el) => el.textContent.includes(name));
    return item?.getAttribute('data-asset-id');
  }, archiveStem);
  await host.click(`[data-asset-id="${card}"]`);
  await host.wait('source URL, author and royalty-free state in live inspector', (url, byline) => {
    return document.querySelector('[data-testid=rights-url]')?.value === url &&
      document.querySelector('[data-testid=rights-author]')?.value === byline &&
      document.querySelector('[data-testid=rights-status-royalty_free]')?.getAttribute('aria-pressed') === 'true';
  }, site.url, author);
  await host.click('[data-testid=rights-certificate-status]');
  assert.equal(await host.eval(() => document.querySelector('[data-testid=rights-certificate-text]').value), certificate);
  const detail = await invoke(host, 'get_asset_detail', { assetId: card });
  assert(Array.isArray(detail.tags));
  const savedTags = detail.tags.map((tag) => tag.toLowerCase());
  assert(savedTags.includes(tags[0].toLowerCase()) && savedTags.includes(extraTag),
    `expected suggested and edited tags: ${JSON.stringify(savedTags)}`);
  assert(!(await readdir(paperLib)).some((name) => /\.txt$/i.test(name)), 'certificate incorrectly copied to PaperLib');
  return card;
}

async function verifySilent(host, portal, site) {
  await host.select(mode, 'silent');
  if (await host.eval((sel) => !!document.querySelector(sel), drawer)) await host.click('[data-portal-close-drawer]');
  await gone(host, 'drawer closed before silent download', drawer);
  await host.eval((sel) => {
    window.fixtureDrawerOpened = false;
    new MutationObserver(() => { if (document.querySelector(sel)) window.fixtureDrawerOpened = true; })
      .observe(document.body, { subtree: true, childList: true });
  }, drawer);
  await portal.fixtureVisit(`${site.url}?step=silent`);
  await portal.clickMock('#silent');
  await until('silent MP3 requested', () => site.requests.get(silentPath) === 1);
  const silentFile = await until('silent media publishes into the PaperLib inbox', async () => {
    return (await readdir(inbox)).find((name) => name.endsWith('.mp3') && name !== `${archiveStem}.mp3`);
  });
  await until('silent MP3 fully published', async () => (await readFile(join(inbox, silentFile)))
    .equals(await readFile(join(root, 'silent.mp3'))));
  await delay(300);
  assert.equal(await host.eval(() => window.fixtureDrawerOpened), false, 'silent download briefly opened the drawer');
  await gone(host, 'silent download keeps the drawer closed', drawer);
  await emptyDownloads();
  await until('both archived files left no staging payloads', async () => (await stagedFiles()).length === 0);
  return silentFile;
}

const [hostPort, portalPort] = await ports();
const site = await mock(root);
let job, host, portal, failure, evidence;
try {
  const mainTarget = (target) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(target.url);
  job = startJob(hostPort, portalPort, site.url);
  await job.ready();
  host = await pageSession(hostPort, mainTarget, 'mount setup');
  await setup(host);
  host.close();
  host = undefined;
  await job.stop();
  job = undefined;
  await unlink(join(root, 'stop-job'));
  job = startJob(hostPort, portalPort, site.url);
  const appPid = await job.ready();
  host = await pageSession(hostPort, mainTarget, 'main');
  const mainPid = await browserPid(hostPort);
  await exists(host, 'isolated PaperLib tab', `${hostTab}[aria-pressed=true]`);
  assert.equal(await host.eval((sel) => document.querySelector(sel).textContent.trim(), hostTab), 'PaperLib');
  await exists(host, 'cold start exposes portal entry', portalTab);
  assert.equal(await listing(portalPort), null, 'portal browser started before activation');
  assert.equal(site.requests.size, 0, 'cold start opened online site');
  const profileContents = await readdir(join(root, 'data', 'portal_webview')).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  });
  assert.deepEqual(profileContents, [], 'cold start instantiated portal profile');
  await host.click(portalTab);
  portal = await pageSession(portalPort, (target) => target.url === site.url, 'portal');
  await exists(portal, 'loopback Mock page rendered', '#media');
  const isolatedBrowserPid = await browserPid(portalPort);
  assert.notEqual(isolatedBrowserPid, mainPid);
  const language = '[data-portal-pixabay-language]';
  assert.equal(await host.eval((selector) => document.querySelector(selector).value, language), 'en');
  await host.select(language, 'zh');
  assert.equal(await host.eval(() => JSON.parse(localStorage.getItem('clipex.portal.pixabay-language'))), 'zh');
  assert.equal(await portal.eval(() => location.href), site.url, 'Changing the entry language navigated the active tab');
  const privilege = await verifyPrivilege(portal);
  await portal.wait('fake sponsor hidden', () => getComputedStyle(document.querySelector('#fake-sponsor')).display === 'none');
  assert.equal(site.requests.get(adPath) ?? 0, 0, 'blocked sponsor reached HTTP mock');
  assert.equal(site.requests.get(pagePath), 1);
  const wide = await nativeWidth(portal);
  const archived = await verifyArchive(host, portal, site, wide);
  const card = await verifyInspector(host, site);
  const firstPortalFaults = [...portal.faults];
  assert.deepEqual(firstPortalFaults, [], 'first portal session console diagnostics');
  portal.close();
  portal = undefined;
  await host.click(portalTab);
  await exists(host, 'portal toolbar returns on reselect', mode);
  portal = await pageSession(portalPort, (target) => target.url.startsWith(site.url), 'reselected portal');
  const silentFile = await verifySilent(host, portal, site);
  assert.deepEqual(await portal.eval(() => window.fixtureFaults), [], 'page fixture reported a JS/CSP failure');
  const sleepPid = await browserPid(portalPort);
  await host.click('[data-portal-sleep]');
  await exists(host, 'hibernate UI', '[data-portal-sleeping]');
  await until('hibernate removes portal target and browser process', async () =>
    (await listing(portalPort)) === null && !pidAlive(sleepPid));
  assert(pidAlive(mainPid), 'hibernating portal affected the independent main WebView2');
  assert.deepEqual(portal.faults, [], 'portal console warnings/errors/CSP violations');
  await host.click(hostTab);
  await host.wait('silent file is indexed without rescan', (name) => [...document.querySelectorAll('[data-asset-id]')]
    .some((card) => card.textContent.includes(name)), silentFile.slice(0, -4));
  assert.deepEqual(host.faults, [], 'main console warnings/errors/CSP violations');
  await emptyDownloads();
  evidence = { result: 'PASS', appPid, mainPid, isolatedBrowserPid, sleepPid, privilege,
    ...archived, card, requests: Object.fromEntries(site.requests), consoleFaults: 0, downloads: 0 };
} catch (error) {
  if (host) console.error('Main DOM:', await snapshot(host).catch(() => ({})), 'Diagnostics:', host.faults);
  if (portal) console.error('Portal diagnostics:', portal.faults, 'Mock requests:', Object.fromEntries(site.requests), 'Stage:', (await stagedFiles()).map((path) => path.split(/[\\/]/).at(-1)));
  failure = error;
} finally {
  portal?.close();
  host?.close();
  try { if (job) await job.stop(); }
  catch (error) { failure = failure ? new AggregateError([failure, error], 'Smoke and cleanup failed') : error; }
  finally { await site.close(); }
}
if (failure) throw failure;
console.log(JSON.stringify(evidence));
