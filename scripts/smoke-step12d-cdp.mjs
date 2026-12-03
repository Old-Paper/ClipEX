// 职责：依次连接隔离 WebView2 CDP 会话并提供可信点击、输入和诊断。
// 输入：隔离进程的回环调试端口、受控 DOM 选择器和轮询条件。
// 输出：命令返回值、浏览器进程 PID、控制台/安全策略异常证据。
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';

export async function until(label, check, timeout = 12000) {
  let lastError;
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    try {
      const outcome = await check();
      if (outcome) return outcome;
    } catch (error) {
      lastError = error;
    }
    await delay(100);
  }
  throw new Error(`Timed out: ${label}`, { cause: lastError });
}

async function endpoint(port, path) {
  const response = await fetch(`http://127.0.0.1:${port}${path}`, { signal: AbortSignal.timeout(700) });
  assert(response.ok, `CDP HTTP ${response.status}`);
  return response.json();
}

export async function listing(port) {
  try { return await endpoint(port, '/json/list'); }
  catch { return null; }
}

async function connect(url, port) {
  const parsed = new URL(url);
  assert.equal(parsed.protocol, 'ws:');
  assert.equal(parsed.hostname, '127.0.0.1');
  assert.equal(Number(parsed.port), port);
  const socket = new WebSocket(url);
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', reject, { once: true });
    AbortSignal.timeout(12000).addEventListener('abort', reject, { once: true });
  });
  let id = 0;
  const pending = new Map();
  const faults = [];
  socket.addEventListener('message', ({ data }) => {
    const message = JSON.parse(data);
    const request = pending.get(message.id);
    if (request) {
      pending.delete(message.id);
      if (message.error) request.reject(new Error(JSON.stringify(message.error)));
      else request.resolve(message.result);
      return;
    }
    const { method, params } = message;
    if (method?.startsWith('Page.download') && process.env.CLIPEX_SMOKE_TRACE) console.log(method, params);
    if (method === 'Runtime.exceptionThrown') faults.push(params.exceptionDetails);
    if (method === 'Runtime.consoleAPICalled' && ['warning', 'error', 'assert'].includes(params.type)) {
      faults.push({ type: params.type, args: params.args.map(({ value, description }) => value ?? description) });
    }
    if (method === 'Log.entryAdded' && ['warning', 'error'].includes(params.entry.level)) faults.push(params.entry);
    if (method === 'Audits.issueAdded' && params.issue.code === 'ContentSecurityPolicyIssue') faults.push(params.issue);
  });
  socket.addEventListener('close', () => {
    for (const request of pending.values()) request.reject(new Error('CDP closed'));
    pending.clear();
  });

  return {
    faults,
    close: () => socket.close(),
    send(method, params = {}) {
      return new Promise((resolve, reject) => {
        const requestId = ++id;
        const timer = setTimeout(() => {
          pending.delete(requestId);
          reject(new Error(`CDP command timeout: ${method}`));
        }, 10000);
        pending.set(requestId, {
          resolve: (result) => { clearTimeout(timer); resolve(result); },
          reject: (error) => { clearTimeout(timer); reject(error); },
        });
        try { socket.send(JSON.stringify({ id: requestId, method, params })); }
        catch (error) { pending.get(requestId).reject(error); pending.delete(requestId); }
      });
    },
  };
}

export async function browserPid(port) {
  const version = await endpoint(port, '/json/version');
  const cdp = await connect(version.webSocketDebuggerUrl, port);
  try {
    const { processInfo } = await cdp.send('SystemInfo.getProcessInfo');
    const pid = processInfo.find((process) => process.type.toLowerCase() === 'browser')?.id;
    assert(Number.isInteger(pid) && pid > 0, 'CDP returned no browser PID');
    return pid;
  } finally { cdp.close(); }
}

export function pidAlive(pid) {
  try { process.kill(pid, 0); return true; }
  catch (error) {
    if (error.code === 'ESRCH') return false;
    throw error;
  }
}

export const snapshot = (page) => page.eval(() => ({ text: document.body.innerText.split('\n').slice(0, 35),
  suggestedNames: [...document.querySelectorAll('[data-portal-stem]')].map((field) => field.value) }));

export async function pageSession(port, predicate, label) {
  const target = await until(`${label} CDP target`, async () => {
    const pages = await listing(port);
    return pages?.find((item) => item.type === 'page' && predicate(item));
  }, 25000);
  const cdp = await connect(target.webSocketDebuggerUrl, port);
  try {
    await Promise.all(['Runtime.enable', 'Log.enable', 'Audits.enable', 'Page.enable'].map((name) => cdp.send(name)));
  } catch (error) {
    cdp.close();
    throw error;
  }
  const evalPage = async (fn, ...args) => {
    const expression = `(${fn})(${args.map((arg) => JSON.stringify(arg)).join(',')})`;
    const output = await cdp.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (output.exceptionDetails) throw new Error(JSON.stringify(output.exceptionDetails));
    return output.result.value;
  };
  return {
    ...cdp,
    eval: evalPage,
    wait: (description, fn, ...args) => until(description, () => evalPage(fn, ...args)),
    async click(selector) {
      const rect = await until(`actionable click target ${selector}`, () => evalPage((sel) => {
        const item = document.querySelector(sel);
        if (!item || item.disabled || item.getAttribute('aria-disabled') === 'true') return false;
        item.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        const { left, top, width, height } = item.getBoundingClientRect();
        const x = left + width / 2;
        const y = top + height / 2;
        const topItem = document.elementFromPoint(x, y);
        return width > 0 && height > 0 && topItem && item.contains(topItem) ? { x, y } : false;
      }, selector));
      await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...rect, button: 'left', clickCount: 1 });
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...rect, button: 'left', clickCount: 1 });
    },
    async clickMock(selector) {
      // CDP input does not reliably reach the native WebView2 renderer.
      // Activate the rendered anchor using CDP's user gesture, without overriding download policy.
      await until(`activate fixture link ${selector}`, () => evalPage((sel) => {
        const link = document.querySelector(sel);
        if (!(link instanceof HTMLAnchorElement) || !link.getClientRects().length) return false;
        link.click();
        return window.fixtureClicks.some(([id]) => id === link.id);
      }, selector));
    },
    async fixtureVisit(url) {
      const navigation = await cdp.send('Page.navigate', { url });
      assert(!navigation.errorText, `Mock navigation failed: ${navigation.errorText}`);
      await until(`fixture ready ${url}`, () => evalPage((expected) => location.href === expected && !!window.fixtureClicks, url));
    },
    async select(selector, value) {
      await until(`select ${selector}`, () => evalPage((sel, next) => {
        const item = document.querySelector(sel);
        if (!(item instanceof HTMLSelectElement) || item.disabled) return false;
        if (![...item.options].some((opt) => opt.value === next)) throw Error('Missing select option');
        item.value = next;
        item.dispatchEvent(new Event('change', { bubbles: true }));
        return true;
      }, selector, value));
    },
    async write(selector, text) {
      await until(`input ${selector}`, () => evalPage((sel) => {
        const input = document.querySelector(sel);
        if (!input || input.disabled) return false;
        input.focus();
        input.select();
        return true;
      }, selector));
      await cdp.send('Input.insertText', { text });
    },
    async enter() {
      const key = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 };
      await cdp.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key, text: '\r' });
      await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    },
  };
}
