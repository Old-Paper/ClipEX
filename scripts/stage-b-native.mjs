// 职责：在无网络监听的真实 WebView2 主窗口上调度 CDP 并核验浏览器归属。
// 输入：验证过的 TEMP 根、Windows Job PID 及顺序化本地验收协议。
// 输出：可信原生鼠标/键盘、实际 DOM、截图及控制台诊断。
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { lstat, readFile, rename, unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { until } from './smoke-step12d-cdp.mjs';

async function read(path) {
  try {
    const meta = await lstat(path);
    assert(meta.isFile() && !meta.isSymbolicLink() && meta.size <= 16 * 1024 * 1024);
    return JSON.parse(await readFile(path, 'utf8'));
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
    return false;
  }
}

function checkEvents(events, faults) {
  for (const { method, params } of events) {
    if (!params || method === 'overflow') faults.push({ method, params });
    else if (method === 'Runtime.exceptionThrown') faults.push(params.exceptionDetails);
    else if (method === 'Runtime.consoleAPICalled' && ['warning', 'error', 'assert'].includes(params.type)) {
      faults.push({ type: params.type, args: params.args.map(({ value, description }) => value ?? description) });
    } else if (method === 'Log.entryAdded' && ['warning', 'error'].includes(params.entry.level)) faults.push(params.entry);
    else if (method === 'Audits.issueAdded' && params.issue.code === 'ContentSecurityPolicyIssue') faults.push(params.issue);
  }
}

async function assertBrowser({ launcher, root }, appPid, browserPid) {
  assert(Number.isInteger(browserPid) && browserPid > 0 && browserPid !== appPid);
  const profile = `'${join(root, 'webview').replaceAll("'", "''")}'`;
  const cmd = `$ErrorActionPreference='Stop'; $p=Get-CimInstance Win32_Process -Filter 'ProcessId=${browserPid}'; ` +
    `if($p.Name -ne 'msedgewebview2.exe' -or !$p.CommandLine.ToLowerInvariant().Contains((${profile}).ToLowerInvariant())` +
    ` -or $p.CommandLine -match '--remote-debugging-(port|pipe|address)') {exit 11}; ` +
    `if($p.ParentProcessId -ne ${appPid}) {exit 12}; 'owned'`;
  const { stdout } = await promisify(execFile)(launcher,
    ['-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(cmd, 'utf16le').toString('base64')],
    { windowsHide: true, timeout: 8000 });
  assert.equal(stdout.trim(), 'owned');
}

export async function nativePage(context, appPid) {
  const dir = join(context.root, 'stage-b-protocol');
  const failure = () => read(join(dir, 'failed'));
  const handshake = await until('native WebView2 protocol handshake', async () =>
    await read(join(dir, 'ready')) || ((await failure()) ? { error: await failure() } : false), 25000);
  assert.equal(handshake.error, undefined, handshake.error);
  assert.equal(handshake.appPid, appPid);
  await assertBrowser(context, appPid, handshake.browserPid);
  let seq = 0;
  let tail = Promise.resolve();
  const faults = [];
  function send(method, params = {}) {
    const operation = tail.then(async () => {
      const key = ++seq;
      await writeFile(join(dir, 'request-new'), JSON.stringify({ seq: key, method, params }), { flag: 'wx' });
      await rename(join(dir, 'request-new'), join(dir, 'request'));
      const responsePath = join(dir, 'response');
      const response = await until(`native WebView2 ${method}`, async () =>
        await read(responsePath) || ((await failure()) ? { terminal: await failure() } : false), 12500);
      assert.equal(response.terminal, undefined, response.terminal);
      await unlink(responsePath);
      assert.equal(response.seq, key);
      checkEvents(response.events, faults);
      if (response.error) throw Error(`${method}: ${response.error}`);
      return response.result;
    });
    tail = operation.catch(() => {});
    return operation;
  }
  for (const name of ['Runtime.enable', 'Log.enable', 'Audits.enable', 'Page.enable']) await send(name);
  const evaluate = async (fn, ...args) => {
    const expression = `(${fn})(${args.map(arg => JSON.stringify(arg)).join(',')})`;
    const output = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (output.exceptionDetails) throw Error(JSON.stringify(output.exceptionDetails));
    return output.result.value;
  };
  try {
    await until('native ClipEX local document', () => evaluate(() => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(location.href)));
  } catch (error) {
    const doc = await evaluate(() => ({ url: location.href, title: document.title, ready: document.readyState })).catch(() => null);
    throw Error(`Stage B document not ready: ${JSON.stringify({ doc, faults })}`, { cause: error });
  }
  return { browserPid: handshake.browserPid, page: {
    send, faults, eval: evaluate, close() {},
    wait: (label, fn, ...args) => until(label, () => evaluate(fn, ...args)),
    async click(selector) {
      const rect = await until(`actionable click target ${selector}`, () => evaluate(sel => {
        const item = document.querySelector(sel);
        if (!item || item.disabled || item.getAttribute('aria-disabled') === 'true') return false;
        item.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        const { left, top, width, height } = item.getBoundingClientRect();
        const x = left + width / 2, y = top + height / 2;
        const topItem = document.elementFromPoint(x, y);
        return width > 0 && height > 0 && topItem && item.contains(topItem) ? { x, y } : false;
      }, selector));
      for (const type of ['mousePressed', 'mouseReleased']) {
        await send('Input.dispatchMouseEvent', { type, ...rect, button: 'left', clickCount: 1 });
      }
    },
  } };
}
