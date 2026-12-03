// 职责：用正式 Release 的两个隔离 WebView 验收编码资源、下载归档、诊断与避让。
// 输入：经校验的临时程序目录、PowerShell 启动器和预期 SHA-256。
// 输出：真实浏览器和归档证据；退出时回收整个 Windows Job。
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { readFile, readdir, unlink, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { browserPid, pageSession, pidAlive, snapshot, until } from './smoke-step12d-cdp.mjs';
import { allocatePorts, failurePath, imagePath, mediaPath, mock, pagePath, scriptPath, signature } from './smoke-step12d-hotfix-mock.mjs';
import { runVisual } from './smoke-step12d-visual.mjs';

const [root, launcher, hash, scenario = 'functional'] = process.argv.slice(2);
assert(root && launcher && /^[a-f0-9]{64}$/i.test(hash), 'Run scripts/smoke-step12d-hotfix.ps1');
assert(['functional', 'visual', 'proxy'].includes(scenario), 'Unknown isolated smoke scenario');
const visual = scenario === 'visual';
const proxy = scenario === 'proxy';
assert.equal(process.env.CLIPEX_MEDIA_SMOKE_ROOT, root, 'launcher did not supply the isolated environment');
const execute = promisify(execFile);
const script = fileURLToPath(new URL('./smoke-step12d-hotfix.ps1', import.meta.url));
const shellArgs = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script];
const paperLib = join(root, 'PaperLib');
const downloads = join(root, 'Downloads');
const guardFlag = join(root, 'data', 'portal-guard-active');
const archiveStem = '热修复离线音频';
const row = '[data-portal-download]';
const retry = '[data-portal-retry]';
const portalTab = '[data-workspace-online="pixabay"]';
const viewport = '[data-portal-native-viewport]';

function startJob(hostPort, portalPort, { url, proxyPort }) {
  const env = {
    ...process.env,
    CLIPEX_PORTAL_SMOKE_URL: url,
    ...(proxyPort ? { CLIPEX_PORTAL_SMOKE_PROXY_PORT: String(proxyPort) } : {}),
    CLIPEX_HOST_SMOKE_CDP: String(hostPort),
    CLIPEX_PORTAL_SMOKE_CDP: String(portalPort),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
  };
  const job = spawn(launcher, [...shellArgs, '-JobChild', '-ExpectedSha256', hash],
    { env, cwd: root, windowsHide: true });
  let stdout = '', stderr = '', launchError, exited = false;
  job.stdout.setEncoding('utf8').on('data', (chunk) => { stdout += chunk; });
  job.stderr.setEncoding('utf8').on('data', (chunk) => { stderr += chunk; });
  job.once('error', (error) => { launchError = error; });
  const done = new Promise((resolve) => job.once('close', (code) => { exited = true; resolve(code); }));
  return {
    async ready() {
      return until('Job-assigned ClipEX PID', () => {
        if (exited) throw Error(stderr || String(launchError ?? stdout));
        return Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || false;
      }, 30000);
    },
    async stop() {
      let code;
      try {
        await writeFile(join(root, 'stop-job'), 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(26000, null, { ref: false })]);
      } finally {
        if (!exited) job.kill(); // The Job handle closes on controller death.
        await done;
        if (stdout.trim()) console.log(stdout.trim());
        if (stderr.trim()) console.error(stderr.trim());
      }
      assert.equal(code, 0, stderr || String(launchError ?? 'Job controller did not exit cleanly'));
      assert.match(stdout, /^JOB_REMAINING=0\s*$/m);
      assert.match(stdout, /^FORCED_CLEANUP=0\s*$/m);
      assert.match(stdout, /^APP_EXIT=0\s*$/m);
    },
  };
}

async function attach(port, appPid, predicate, label) {
  let lastProbe = '';
  const owner = await until(`${label} CDP is loopback and Job-owned`, async () => {
    const { stdout } = await execute(launcher, [...shellArgs, '-ProbePort', String(port), '-AppPid', String(appPid)],
      { cwd: root, timeout: 12000, windowsHide: true });
    lastProbe = stdout.trim();
    return Number(/^OWNED=(\d+)\s*$/m.exec(stdout)?.[1]) || false;
  }, 26000).catch((error) => { throw Error(`${error.message} (${lastProbe})`, { cause: error }); });
  assert.equal(await browserPid(port), owner, `${label} CDP browser is not the validated listener`);
  return { page: await pageSession(port, predicate, label), pid: owner };
}

const invoke = (page, command, payload = {}) => page.eval((name, args) => window.__TAURI_INTERNALS__.invoke(name, args), command, payload);
const has = (page, selector) => page.wait(selector, (sel) => !!document.querySelector(sel), selector);
const ready = (host) => has(host, `${viewport}[data-portal-status="ready"]`);
const noFaults = (page, name) => assert.deepEqual(page.faults, [], `${name} console/CSP: ${JSON.stringify(page.faults)}`);

async function prime(host) {
  await host.wait('Tauri host initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
  const settings = await invoke(host, 'get_settings');
  await invoke(host, 'update_settings', { settings: { ...settings, close_to_tray: false } });
  assert.deepEqual(await invoke(host, 'list_roots'), [], 'non-empty library on isolated startup');
  const mounted = await invoke(host, 'add_root', { path: paperLib });
  assert.match(mounted.root_id, /^[a-f0-9-]{36}$/i);
  return mounted.root_id;
}

async function rendered(host, portal, url) {
  await ready(host);
  const proof = await portal.wait('encoded script executed and image rendered', (expected) => {
    const img = document.querySelector('#encoded-image');
    if (location.href !== expected || document.querySelector('#script-proof')?.textContent !== '百分号脚本已执行'
      || !img?.complete || img.naturalWidth !== 37 || img.naturalHeight !== 23 || !img.getClientRects().length) return false;
    return { width: img.naturalWidth, height: img.naturalHeight,
      assetUrl: img.currentSrc, tauri: typeof window.__TAURI__, internals: typeof window.__TAURI_INTERNALS__ };
  }, url);
  assert.equal(proof.assetUrl, new URL(imagePath, url).href);
  assert.equal(proof.tauri, 'undefined');
  assert.equal(proof.internals, 'undefined');
  assert.deepEqual(await portal.eval(() => window.fixtureFaults), []);
  noFaults(portal, 'Mock renderer');
  return proof;
}

async function archive(host, portal, site, rootId) {
  await portal.clickMock('#media');
  await has(host, '[data-portal-drawer]');
  await has(host, row);
  assert.equal(await host.eval((selector) => document.querySelectorAll(selector).length, row), 1);
  assert.equal(site.count(mediaPath, 200), 1);
  const { path: rawPath } = site.responses.find(({ path, status }) => path === mediaPath && status === 200);
  const rawQuery = Buffer.from(rawPath.split('?')[1], 'ascii');
  assert(rawQuery.length > 2500);
  assert.deepEqual(rawQuery, Buffer.from(`signature=${signature}`, 'ascii'));
  assert.deepEqual(await readdir(downloads), []);
  if (!(await host.eval(() => !document.querySelector('[data-portal-archive]').disabled))) {
    await host.click('[data-portal-destination]');
    await host.select('[data-portal-root]', rootId);
    await host.click('[data-portal-folder=""]');
  }
  await host.write('[data-portal-stem]', archiveStem);
  await host.wait('archive filename field updated', (name) => document.querySelector('[data-portal-stem]')?.value === name, archiveStem);
  await host.click('[data-portal-archive]');
  await host.wait('archive UI removed completed download', (selector) => !document.querySelector(selector), row);
  const archived = await readFile(join(paperLib, `${archiveStem}.mp3`));
  assert.deepEqual(archived, site.mp3, 'archived bytes differ from downloaded fixture');
  assert.deepEqual(await readdir(paperLib), [`${archiveStem}.mp3`]);
  assert.deepEqual(await readdir(downloads), []);
  await host.click('[data-workspace-root]');
  const assetId = await host.wait('archived asset indexed without rescan', (name) => {
    const card = [...document.querySelectorAll('[data-asset-id]')].find((item) => item.textContent.includes(name));
    return card?.getAttribute('data-asset-id');
  }, archiveStem);
  const detail = await invoke(host, 'get_asset_detail', { assetId });
  assert.equal(detail.abs_path?.toLowerCase(), join(paperLib, `${archiveStem}.mp3`).toLowerCase());
  assert.equal(Number(detail.size_bytes), archived.length);
  await host.click(portalTab);
  await ready(host);
  return { bytes: archived.length, mp3_sha256: site.sha256, mp3_header: 'ID3', assetId,
    signatureQueryBytes: rawQuery.length, signatureQuerySha256: createHash('sha256').update(rawQuery).digest('hex') };
}

async function clickRetry(host) {
  assert.equal(await host.eval((sel) => document.querySelector(sel)?.textContent, retry), '立即重试');
  await host.click(retry);
}

async function abortAndDiagnose(host, portal, site) {
  assert.deepEqual(await portal.eval(() => window.fixtureFaults), []);
  noFaults(portal, 'Mock before deliberate TCP reset');
  // Keep diagnostics subscribed. The intentional socket reset is a transport failure, not a script failure.
  await portal.eval((url) => { setTimeout(() => location.assign(url), 150); }, site.failUrl);
  await has(host, `${viewport}[data-portal-status="error"]`);
  assert(site.count(failurePath, 'TCP_RESET') >= 1, 'the same-origin socket was not reset');
  const diagnostic = await host.eval(() => ({
    stage: document.querySelector('[data-portal-diagnostic-stage]')?.textContent,
    code: document.querySelector('[data-portal-diagnostic-code]')?.textContent,
    message: document.querySelector('[data-portal-diagnostic-message]')?.textContent,
    title: document.querySelector('[role="alert"] h2')?.textContent,
  }));
  assert.equal(diagnostic.stage, 'navigation');
  assert.equal(diagnostic.title, '素材网页加载失败');
  // WebView2 Runtime may classify a deliberate TCP reset differently by version.
  const expected = new Map([
    ['WebErrorStatus CONNECTION_ABORTED (9)', '网页连接被中断'],
    ['WebErrorStatus CONNECTION_RESET (10)', '网页连接被重置'],
    ['WebErrorStatus CANNOT_CONNECT (12)', '无法连接到网站'],
  ]);
  assert(expected.has(diagnostic.code), JSON.stringify(diagnostic));
  assert(diagnostic.message?.includes(expected.get(diagnostic.code)), JSON.stringify(diagnostic));
  assert(!diagnostic.message?.includes(site.failUrl), 'diagnostic leaked URL');
  return diagnostic;
}

const [hostPort, portalPort] = await allocatePorts();
const site = await mock(root, { visual, proxy });
let job, host, portal, failure, evidence;
try {
  const originPort = Number(new URL(site.url).port);
  assert(![hostPort, portalPort].includes(originPort) && ![hostPort, portalPort].includes(site.proxyPort),
    'fixture and CDP ports must be distinct');
  job = startJob(hostPort, portalPort, site);
  const isHost = ({ url }) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(url);
  host = (await attach(hostPort, await job.ready(), isHost, 'setup host')).page;
  const rootId = await prime(host);
  noFaults(host, 'mount setup host');
  host.close();
  host = undefined;
  const setupJob = job;
  job = undefined;
  await setupJob.stop();
  await unlink(join(root, 'stop-job'));
  // Restart: IPC mount isolates setup from React's normal first-load root selection.
  job = startJob(hostPort, portalPort, site);
  const appPid = await job.ready();
  const main = await attach(hostPort, appPid, isHost, 'host');
  host = main.page;
  await has(host, `[data-workspace-root="${rootId}"][aria-pressed="true"]`);
  assert.equal(site.responses.length, 0, 'cold start contacted Mock before opening portal');
  await host.click(portalTab);
  const open = (url, label) => attach(portalPort, appPid, (target) => target.url === url, label);
  let child = await open(site.url, 'portal');
  portal = child.page;
  assert.notEqual(child.pid, main.pid, 'portal uses main browser process');
  const renderProof = await rendered(host, portal, site.url);
  for (const path of [pagePath, scriptPath, imagePath]) assert(site.count(path, 200) >= 1, `${path} lacks a complete GET 200`);
  if (visual) {
    const visualProof = await runVisual({ host, portal, launcher, root, appPid, hostPid: main.pid, portalPid: child.pid,
      getPortal: () => open(site.url, 'reopened portal') });
    noFaults(host, 'visual host');
    evidence = { result: 'PASS', release_sha256: hash, appPid, visualProof };
  } else {
    const archiveProof = await archive(host, portal, site, rootId);
    const diagnostic = await abortAndDiagnose(host, portal, site);
    await until('failed portal browser exits', () => !pidAlive(child.pid));
    noFaults(portal, 'deliberately failed navigation');
    portal.close();
    portal = undefined;
    site.restore();
    await clickRetry(host);
    child = await open(site.failUrl, 'portal after navigation retry');
    portal = child.page;
    await rendered(host, portal, site.failUrl);
    assert(site.count(failurePath, 200) >= 1, 'retry never restored the failed target URL');

    await writeFile(guardFlag, '', { flag: 'wx' });
    await has(host, `${viewport}[data-portal-status="guard_paused"]`);
    const guard = await host.eval(() => ({
      process: document.querySelector('[data-portal-guard-process]')?.textContent,
      notice: document.querySelector('[data-portal-diagnostic-message]')?.textContent,
    }));
    assert.equal(guard.process, '剪辑进程：Adobe Premiere Pro.exe');
    assert.match(guard.notice, /检测到剪辑软件运行.*手动重试/);
    await until('Guard disposes portal browser, not host browser', () => !pidAlive(child.pid) && pidAlive(main.pid));
    noFaults(portal, 'Mock before Guard shutdown');
    portal.close();
    portal = undefined;
    const beforeGuardRetry = site.count(failurePath, 200);
    await unlink(guardFlag);
    await clickRetry(host);
    child = await open(site.failUrl, 'portal after Guard retry');
    portal = child.page;
    await rendered(host, portal, site.failUrl);
    assert(site.count(failurePath, 200) > beforeGuardRetry, 'Guard retry did not load the page again');
    noFaults(host, 'host');
    noFaults(portal, 'recovered Mock');
    evidence = { result: 'PASS', release_sha256: hash, appPid, hostBrowserPid: main.pid, childBrowserPid: child.pid,
      renderProof, archiveProof, diagnostic, guard, consoleFaults: 0, replies: site.responses };
  }
} catch (error) {
  if (host) console.error('Host DOM:', await snapshot(host).catch(() => ({})), 'CDP faults:', host.faults);
  if (portal) console.error('Portal CDP faults:', portal.faults);
  console.error('Mock replies:', site.responses, site.proxyEvidence() ?? 'direct fixture');
  failure = error;
} finally {
  portal?.close();
  host?.close();
  try { await job?.stop(); }
  catch (error) { failure = failure ? new AggregateError([failure, error], 'Smoke and Job cleanup failed') : error; }
  finally { await site.close(); }
}
if (failure) throw failure;
if (proxy) {
  const proof = site.proxyEvidence();
  assert.equal(proof.directConnections, 0, 'Portal attempted a direct connection to the origin trap');
  assert.equal(proof.rejectedRequests, 0, 'Proxy received an unexpected request');
  evidence.proxyProof = proof;
}
console.log(JSON.stringify(evidence));
