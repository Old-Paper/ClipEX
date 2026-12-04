// 职责：启动隔离 Stage B Release 的 Windows Job，并收集原生 WebView2 验收证据。
// 输入：核验过的可执行文件和独立 TEMP 根，及通过正式页面执行的验收函数。
// 输出：已验证归属的 WebView2 CDP、控制台异常和进程树退出证据。
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readdir, writeFile } from 'node:fs/promises';
import { delimiter, dirname, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { pidAlive, until } from './smoke-step12d-cdp.mjs';
import { nativePage } from './stage-b-native.mjs';

const script = fileURLToPath(new URL('./stage-b-smoke.ps1', import.meta.url));
const proxy = 'http://127.0.0.1:1';

function start({ root, launcher, release, hash, rclone }) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(WEBVIEW2_|CLIPEX_|_?RCLONE_|(?:HTTP|HTTPS|ALL|NO)_PROXY$|PATH$|(?:LOCAL)?APPDATA$)/i.test(key)));
  Object.assign(env, {
    CLIPEX_STAGE_B_SMOKE: '1',
    CLIPEX_MEDIA_SMOKE_ROOT: root,
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    Path: [dirname(rclone), join(process.env.SystemRoot ?? 'C:\\Windows', 'System32')].join(delimiter),
    HTTP_PROXY: proxy,
    HTTPS_PROXY: proxy,
    ALL_PROXY: proxy,
    NO_PROXY: '127.0.0.1,tauri.localhost,asset.localhost,ipc.localhost',
  });
  const child = spawn(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
    '-File', script, '-JobChild', '-Release', release, '-ExpectedSha256', hash], { cwd: root, env, windowsHide: true });
  let stdout = '', stderr = '', ended = false, launchError;
  child.stdout.setEncoding('utf8').on('data', text => { stdout += text; });
  child.stderr.setEncoding('utf8').on('data', text => { stderr += text; });
  child.once('error', error => { launchError = error; });
  const done = new Promise(resolve => child.once('close', code => { ended = true; resolve(code); }));
  return {
    async ready() {
      const outcome = await until('Job-assigned ClipEX PID', () =>
        Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || (ended ? 'ended' : false), 25000);
      if (outcome === 'ended') throw Error(`Stage B Job launch failed: ${launchError?.message ?? (stderr.trim() || await done)}`);
      return outcome;
    },
    async stop() {
      let code;
      try {
        if (!ended) await writeFile(join(root, 'stop-job'), 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(27000, null, { ref: false })]);
      } finally {
        if (!ended) child.kill(); // Controller owns the kill-on-close Windows Job.
        await done;
      }
      for (const [line] of stdout.matchAll(/^(?:APP_PID|APP_EXIT|FORCED_CLEANUP|JOB_DRAIN_MS|JOB_REMAINING)=(?:\d+|forced)$/gm)) {
        console.log(line);
      }
      assert.equal(code, 0, `Stage B Job controller failed: ${stderr.trim()}`);
      assert(/^JOB_REMAINING=0\s*$/m.test(stdout), 'Stage B Job retained fixture processes');
      assert(/^APP_EXIT=0\s*$/m.test(stdout), 'Stage B ClipEX did not exit normally');
      assert(/^FORCED_CLEANUP=0\s*$/m.test(stdout), 'Stage B needed forced process cleanup');
    },
  };
}

export async function withRelease(context, exercise) {
  const job = start(context);
  const failures = [];
  let appPid, browserPid, page, result;
  try {
    appPid = await job.ready();
    ({ browserPid, page } = await nativePage(context, appPid));
    await page.wait('ClipEX Release title', () => document.title === 'ClipEX');
    await page.send('Page.addScriptToEvaluateOnNewDocument', { runImmediately: true, source: `(${() => {
      const faults = { error: 0, rejection: 0, csp: 0 };
      const clicks = [];
      Object.defineProperty(window, '__stageBSmoke', { value: { faults, clicks } });
      for (const [event, key] of [['error', 'error'], ['unhandledrejection', 'rejection'], ['securitypolicyviolation', 'csp']]) {
        window.addEventListener(event, () => { faults[key]++; });
      }
      window.addEventListener('click', event => {
        const control = event.target?.closest('[data-testid]')?.getAttribute('data-testid');
        if (control) clicks.push({ control, trusted: event.isTrusted });
      }, true);
    }})();` });
    result = await exercise(page, context);
    await delay(200);
    assert.deepEqual(await page.eval(() => window.__stageBSmoke.faults), { error: 0, rejection: 0, csp: 0 });
    assert.deepEqual(page.faults, [], 'Stage B WebView2 reported a console/CSP/runtime fault');
  } catch (error) {
    failures.push(error);
    if (!page) {
      const names = async dir => readdir(dir).catch(error => [error.code]);
      console.error('fixture_startup=' + JSON.stringify({ appAlive: appPid ? pidAlive(appPid) : false,
        root: await names(context.root), data: await names(join(context.root, 'data')),
        webview: await names(join(context.root, 'webview')),
        protocol: await names(join(context.root, 'stage-b-protocol')) }));
    }
    if (page?.faults.length) console.error('webview_faults=' + JSON.stringify(page.faults).slice(0, 3000));
    if (page) {
      const diagnosis = await page.eval(() => {
        const panel = document.querySelector('#settings-panel-sync');
        return panel?.innerText.slice(0, 1800);
      }).catch(() => null);
      if (diagnosis) console.error('sync_panel=' + JSON.stringify(diagnosis));
    }
  } finally {
    page?.close();
    try {
      await job.stop();
      if (appPid) await until('owned ClipEX process gone', () => !pidAlive(appPid), 5000);
      if (browserPid) await until('owned WebView2 process gone', () => !pidAlive(browserPid), 5000);
    } catch (error) { failures.push(error); }
  }
  if (failures.length) throw new AggregateError(failures, 'Stage B isolated Release failed');
  return { ...result, appPid, browserPid, consoleErrors: 0, consoleWarnings: 0, cspViolations: 0,
    unhandledExceptions: 0, fixtureProcessesRemaining: 0 };
}
