// 职责：编排离线双站物理验收和预检；仅确定性密封夹具允许子 WebView CDP 输入。
// 输入：13-C 已校验的同哈希副本、一次性根、隔离 Job、待验证场景。
// 输出：逐站按钮就绪/真实反馈、唯一落盘与元数据、隔离进程归零证据。
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { ownedWebView, runIsolated } from './smoke-step13c-runtime.mjs';
import { pageSession, pidAlive, until } from './smoke-step12d-cdp.mjs';
import { seedLibrary, chooseFolder, navigate, panels, invoke } from './phase4-ui.mjs';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';
import { samples, verifySave, waitButton } from './phase4-evidence.mjs';

const [root, launcher, hash, ffmpeg, ffprobe, mode] = process.argv.slice(2);
assert(root && launcher && /^[a-f\d]{64}$/i.test(hash) && ffmpeg && ffprobe && ['Preflight','Witness','Lifecycle','Deterministic'].includes(mode), 'Use smoke-step13c.ps1 -Phase4');
const [nodeMajor, nodeMinor] = process.versions.node.split('.').map(Number);
assert(nodeMajor >= 22, 'Phase 4 requires Node.js 22+');
assert(mode !== 'Deterministic' || nodeMajor > 22 || nodeMinor >= 13, 'Deterministic readback requires Node.js 22.13+ (node:sqlite)');
const context = { root, launcher, hash, ffmpeg, ffprobe, phase4: true };
let portalPid, seeded;

function reportDeterministicFaults(faults, sample) {
  const classified = { tauriParallelIpcParser: 0, fixtureInlineHandlerBlocked: 0, fixtureInlineHandlerIssue: 0 };
  const unexpected = [];
  const fixtureInlineFaults = faults.filter(f => sample.id === 'myinstants' && f.source === 'security' && f.url === sample.page &&
    f.text?.startsWith("Executing inline event handler violates the following Content Security Policy directive 'default-src 'none''"));
  for (const f of faults) {
    const parser = f.type === 'error' && f.args?.length === 1 && typeof f.args[0] === 'string' && f.args[0];
    const ipc = parser && (/^JSON error: (?:expected value at line 1 column 1|expected ident at line 1 column 2|(?:invalid number|number out of range) at line 1 column [2-9])$/.test(parser) ||
      /^JSON error: invalid type: (?:integer `\d{1,8}`|floating point `\d+(?:\.\d+)?(?:e[+-]?\d+)?`), expected struct Message at line 1 column [1-9]$/.test(parser));
    const csp = f.details?.contentSecurityPolicyIssueDetails;
    if (ipc) {
      // Tauri's generic JSON parser also sees the sniffer's UUID+newline uplink. Never log the token prefix.
      classified.tauriParallelIpcParser++;
    } else if (fixtureInlineFaults.includes(f)) {
      // Disabled controls can retarget the mouse to the fixture card's inline play handler. CSP must still block it.
      classified.fixtureInlineHandlerBlocked++;
    } else if (fixtureInlineFaults.length > classified.fixtureInlineHandlerIssue && f.code === 'ContentSecurityPolicyIssue' &&
      csp?.contentSecurityPolicyViolationType === 'kInlineViolation' &&
      ['script-src-attr', 'default-src'].includes(csp.violatedDirective) && !csp.isReportOnly) {
      classified.fixtureInlineHandlerIssue++;
    } else {
      unexpected.push({ type: f.source ?? f.type ?? f.code ?? 'runtime',
        detail: csp?.violatedDirective ?? (f.text ?? f.args?.[0] ?? f.exception?.description ?? '').toString().slice(0, 180)
          .replace(/`[a-f\d]{1,8}`/gi, '`[redacted]`') });
    }
  }
  console.log(JSON.stringify({ site: sample.id, classifiedRemoteDiagnostics: classified, unexpected: unexpected.length }));
  assert.deepEqual(unexpected, [], 'unexpected deterministic remote-page diagnostics');
}

async function exercise(host, { app, webview, port, releaseMcp }) {
  await until('offline handler handshake for this exact PID', async () => (await readFile(join(root, 'phase4-fixture.ready'), 'utf8')) === String(app));
  const rootId = await chooseFolder(host, seeded.rootId);
  console.log(`fixture_setup_host_faults=${host.faults.length}`);
  await releaseMcp(); // reserved second port is used exclusively by the isolated child WebView, not MCP.
  let names = await readdir(join(root, 'FixtureLibrary', 'Saved'));
  assert.deepEqual(names, []);
  const requests = [];
  const deterministic = mode === 'Deterministic' && (await import('./phase4-deterministic.mjs')).deterministicSite;
  for (const [i, sample] of samples.entries()) {
    if (i) {
      await host.click('[data-portal-new-tab]');
      await host.wait('new local start page', () => !!document.querySelector('[data-portal-start-page]'));
    }
    await navigate(host, sample.id, sample.page);
    portalPid = await ownedWebView(context, port, app, join(root, 'data', 'portal_webview'));
    assert.notEqual(webview, portalPid);
    const remote = await pageSession(port, t => t.url === sample.page, `isolated ${sample.id}`);
    // Preflight/Witness/Layout checks receive a restricted observer, never a page input handle.
    const observer = { send: (method, params) => {
      assert(['DOM.getDocument', 'Page.getLayoutMetrics'].includes(method));
      return remote.send(method, params);
    } };
    try {
      if (mode === 'Lifecycle') {
        await panels(host, observer, false);
        break;
      }
      if (!i) {
        if (mode === 'Preflight' && process.env.CLIPEX_PHASE4_DIAG === '1') {
          const { diagnostics } = await import('./phase4-diagnostics.mjs');
          await diagnostics(host, remote, sample.page);
        }
        await panels(host, observer);
        if (!deterministic) await waitButton(observer, sample, '↓ 保存');
        if (mode === 'Preflight') {
          assert.deepEqual(await readdir(join(root, 'FixtureLibrary', 'Saved')), []);
          console.log('preflight=first_real_button_ready human_clicks=0');
          break;
        }
      }
      if (i) {
        const view = await until('Pin observed by active sniffer before requesting hover', async () => {
          const state = await invoke(host, 'portal_state');
          const observed = await invoke(host, 'portal_sniffer_view', { tabId: state.active_tab_id });
          return observed?.page === sample.page && observed.items.some(x => x.kind === 'image');
        });
        assert(view);
      }
      if (deterministic) {
        names = await deterministic(host, { root, rootId, sample, names, requests, remote, context,
          reload: () => host.click('[data-portal-navigation] [aria-label="刷新"]') });
        reportDeterministicFaults(remote.faults, sample);
        continue;
      }
      const { observeWitness } = await import('./phase4-observe.mjs');
      const trace = await observeWitness(remote, sample, root, names.length);
      console.log(i ? 'ACTION_2：请把鼠标移到 Phase4 Pin 图片上，点击一次浮出的「↓ 保存」。' : 'ACTION_1：请亲手点击 Phase4 Chime 卡片内的「↓ 保存」一次。');
      let feedbackError;
      try { await waitButton(observer, sample, '✓ 已保存', 8 * 60 * 1000, trace.snapshot); }
      catch (error) { feedbackError = error; }
      finally { await trace.report(); }
      if (feedbackError) {
        if ((await readdir(join(root, 'FixtureLibrary', 'Saved'))).length > names.length) {
          await verifySave(host, root, rootId, sample, names, '未证实按钮回执');
        }
        throw feedbackError;
      }
      names = await verifySave(host, root, rootId, sample, names);
      assert.equal(remote.faults.length, 0, 'unexpected remote-page diagnostics');
    } finally { remote.close(); }
  }
  if (mode !== 'Witness') {
    await host.click('[data-portal-settings]');
    await host.click('[data-portal-leave]');
    await host.wait('back to local library', () => !!document.querySelector('[data-browser-enter]') && !document.querySelector('[data-workspace-online-viewport]'));
    if (mode === 'Lifecycle') {
      await host.click('[data-browser-enter]');
      await host.click('[data-portal-new-tab]');
      await host.wait('reopened local start page', () => !!document.querySelector('[data-portal-start-page]'));
      await navigate(host, samples[1].id, samples[1].page);
      portalPid = await ownedWebView(context, port, app, join(root, 'data', 'portal_webview'));
      const active = await pageSession(port, t => t.url === samples[1].page, 'live site before tray close');
      active.close();
    }
  }
  if (mode === 'Witness' || mode === 'Lifecycle') {
    const settings = await invoke(host, 'get_settings');
    assert.equal((await invoke(host, 'update_settings', { settings: { ...settings, close_to_tray: true } })).close_to_tray, true);
    context.finish = async () => {
      const helper = fileURLToPath(new URL('./phase4-exit.ps1', import.meta.url));
      const { stdout } = await promisify(execFile)(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', helper,
        '-App', String(app), '-Root', root, '-ExpectedSha256', hash, '-MainBrowser', String(webview), '-PortalBrowser', String(portalPid)],
        { timeout: 45000, windowsHide: true });
      assert(stdout.includes('tray_resident_without_webviews=true tray_quit=true'));
      console.log('tray_resident_without_webviews=true tray_quit=true');
    };
  }
  return { phase4: mode, filings: names.length };
}

try {
  // Seed the empty library before a clean startup so old Tauri listener IDs cannot cross a page reload.
  seeded = await runIsolated({ ...context, phase4: false }, host => seedLibrary(host, context));
  const evidence = await runIsolated(context, exercise);
  await until('isolated portal browser PID exited', () => portalPid && !pidAlive(portalPid));
  console.log(JSON.stringify({ ...evidence, portalPid }));
} catch (error) {
  for (const err of error.errors ?? [error]) console.error(err.message, err.cause?.message ?? '');
  process.exitCode = 1;
}
