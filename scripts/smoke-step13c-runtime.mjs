// 职责：启动并核验同哈希 Release 的隔离 Job、回环端口和运行时审计。
// 输入：专用临时根、PowerShell、FFmpeg/FFprobe 和本次隔离测试的令牌。
// 输出：原生 WebView2 诊断、受控进程退出与文件明文检查，不输出令牌。
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { readFile, readdir, unlink, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { delimiter, dirname, join, relative } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { browserPid, pageSession, pidAlive, until } from './smoke-step12d-cdp.mjs';

const script = fileURLToPath(new URL('./smoke-step13c.ps1', import.meta.url));
const system32 = join(process.env.SystemRoot ?? process.env.WINDIR ?? 'C:\\Windows', 'System32');
const run = promisify(execFile);

async function bind() {
  const server = createServer();
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  return server;
}

const releasePort = (server) => new Promise((resolve, reject) => {
  server.close((error) => error ? reject(error) : resolve());
});

async function reservePorts() {
  const cdp = await bind();
  try {
    const mcp = await bind();
    return { cdp: cdp.address().port, mcp: mcp.address().port, releaseMcp: () => releasePort(mcp) };
  } finally {
    await releasePort(cdp);
  }
}

async function listeners(port) {
  // Do not filter with `-p TCP`: the isolation check also rejects IPv6 listeners.
  const { stdout } = await run(join(system32, 'netstat.exe'), ['-ano'],
    { windowsHide: true, timeout: 3000 });
  return stdout.split(/\r?\n/).map((row) => row.trim().split(/\s+/))
    .filter(([protocol, local, remote]) => protocol === 'TCP' && local?.endsWith(`:${port}`) && remote?.endsWith(':0'))
    .map(([, local, , , pid]) => [local, Number(pid)]);
}

async function loopbackOwner(port) {
  const entries = await until(`IPv4 loopback listener on ${port}`, async () => {
    const found = await listeners(port);
    return found.length ? found : false;
  }, 25000);
  const [[address, pid]] = entries;
  assert(entries.length === 1 && address === `127.0.0.1:${port}` && Number.isInteger(pid) && pid > 0,
    'Port listener was not IPv4-loopback-only');
  return pid;
}

export async function ownedWebView({ launcher, root }, port, app, profile = join(root, 'webview')) {
  // Confirm Windows process/profile ownership before opening any CDP connection.
  const pid = await loopbackOwner(port);
  const query = `$ProgressPreference='SilentlyContinue';` +
    '$ErrorActionPreference="Stop";[Console]::OutputEncoding=[Text.UTF8Encoding]::new();' +
    `$p=Get-CimInstance -ClassName Win32_Process -Filter 'ProcessId=${pid}';` +
    'if ($p.Name -eq "msedgewebview2.exe") { [Console]::WriteLine($p.CommandLine) }';
  const encodedQuery = Buffer.from(query, 'utf16le').toString('base64');
  try {
    const { stdout } = await run(launcher, ['-NoProfile', '-NonInteractive', '-EncodedCommand', encodedQuery],
      { windowsHide: true, timeout: 8000 });
    assert(pid !== app && stdout.toLowerCase().includes(profile.toLowerCase()),
      'CDP listener does not use this Job’s isolated WebView2 profile');
  } catch {
    throw new Error('Could not verify the isolated WebView2 listener against the Windows process table');
  }
  assert.equal(await browserPid(port), pid, 'WebView2 CDP process does not match netstat');
  return pid;
}

function startJob({ root, launcher, hash, ffmpeg, ffprobe, phase4Port, systemPathOnly }, port) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(WEBVIEW2_|CLIPEX_|(?:HTTP|HTTPS|ALL|NO)_PROXY$|PATH$|(?:LOCAL)?APPDATA$)/i.test(key)));
  Object.assign(env, {
    CLIPEX_MEDIA_SMOKE_ROOT: root,
    CLIPEX_MCP_SMOKE: '1',
    CLIPEX_HOST_SMOKE_CDP: String(port),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    LOCALAPPDATA: join(root, 'local'),
    APPDATA: join(root, 'roaming'),
    Path: systemPathOnly ? system32 : [dirname(ffprobe), dirname(ffmpeg), system32].join(delimiter),
    HTTP_PROXY: 'http://127.0.0.1:1',
    HTTPS_PROXY: 'http://127.0.0.1:1',
    ALL_PROXY: 'http://127.0.0.1:1',
    NO_PROXY: '127.0.0.1,tauri.localhost,asset.localhost,ipc.localhost',
  });
  if (phase4Port) {
    delete env.CLIPEX_MCP_SMOKE;
    Object.assign(env, { CLIPEX_PORTAL_PHASE4: '1', CLIPEX_PORTAL_SMOKE_CDP: String(phase4Port) });
  }
  const child = spawn(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
    '-File', script, '-JobChild', '-ExpectedSha256', hash], { env, windowsHide: true });
  let stdout = '', stderr = '', spawnCode, ended = false;
  child.stdout.setEncoding('utf8').on('data', (part) => { stdout += part; });
  child.stderr.setEncoding('utf8').on('data', (part) => { stderr += part; });
  child.once('error', (error) => { spawnCode = error.code; });
  const done = new Promise((resolve) => child.once('close', (code) => { ended = true; resolve(code); }));
  const signal = join(root, 'stop-job');
  return {
    async ready() {
      const outcome = await until('Job-assigned ClipEX PID', () =>
        Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || (ended ? 'ended' : false), 20000);
      if (outcome === 'ended') throw new Error(`Isolated Job controller exited during startup (${spawnCode ?? await done})`);
      return outcome;
    },
    async stop() {
      let code;
      try {
        if (!ended) await writeFile(signal, 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(26000, null, { ref: false })]);
      } finally {
        if (!ended) child.kill(); // Closing the Job controller also terminates its assigned process tree.
        await done;
        await unlink(signal).catch((error) => { if (error.code !== 'ENOENT') throw error; });
      }
      for (const [line] of stdout.matchAll(/^(?:APP_PID|APP_EXIT|FORCED_CLEANUP|JOB_DRAIN_MS|JOB_REMAINING)=(?:\d+|forced)$/gm)) {
        console.log(line);
      }
      assert.equal(code, 0, 'Isolated Job controller failed to stop normally');
      assert(!stderr.trim(), 'Isolated Job controller reported stderr output');
      // Use test() rather than an assertion that could serialize arbitrary child output.
      assert(/^JOB_REMAINING=0\s*$/m.test(stdout), 'Isolation Job had residual processes');
      assert(/^APP_EXIT=0\s*$/m.test(stdout), 'Isolated ClipEX exited abnormally');
      assert(/^FORCED_CLEANUP=0\s*$/m.test(stdout), 'Isolated ClipEX needed forced cleanup');
    },
  };
}

async function monitor(page) {
  const { identifier } = await page.send('Page.addScriptToEvaluateOnNewDocument', { runImmediately: true, source: `(${() => {
    const signal = { errors: 0, unhandled: 0, csp: 0 };
    Object.defineProperty(window, '__clipexStep13cFaults', { value: signal });
    window.addEventListener('error', () => { signal.errors++; });
    window.addEventListener('unhandledrejection', () => { signal.unhandled++; });
    window.addEventListener('securitypolicyviolation', () => { signal.csp++; });
  }})();` });
  assert(identifier, 'Could not register isolated WebView2 diagnostics');
}

export async function runIsolated(context, task) {
  const ports = await reservePorts();
  const job = startJob({ ...context, phase4Port: context.phase4 ? ports.mcp : undefined }, ports.cdp);
  let app, webview, page, evidence, mcpReserved = true;
  const failures = [];
  try {
    app = await job.ready();
    webview = await ownedWebView(context, ports.cdp, app);
    page = await pageSession(ports.cdp, (target) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(target.url), 'STEP 13-C isolated desktop');
    await page.wait('ClipEX host title', () => document.title === 'ClipEX');
    await monitor(page);
    const releaseMcp = async () => {
      assert(mcpReserved, 'Reserved MCP port already released');
      await ports.releaseMcp();
      mcpReserved = false;
    };
    const verifyMcp = async () => {
      assert.equal(await loopbackOwner(ports.mcp), app, 'MCP listener PID does not match the isolated ClipEX Job');
    };
    evidence = await task(page, { port: ports.mcp, releaseMcp, verifyMcp, app, webview });
    await delay(200);
    const domFaults = await page.eval(() => window.__clipexStep13cFaults);
    assert.deepEqual(domFaults, { errors: 0, unhandled: 0, csp: 0 });
    if (context.phase4 && page.faults.length) {
      for (const fault of page.faults) {
        const text = String(fault.text ?? fault.args?.[0] ?? '');
        const category = /404/.test(text) ? 'http_404' : /403/.test(text) ? 'http_403' : /failed to load resource/i.test(text) ? 'resource_failure' : /blocked aria-hidden/i.test(text) ? 'aria_hidden_focus' : 'other';
        const url = (() => { try { return new URL(fault.url).hostname; } catch { return null; } })();
        console.error(JSON.stringify({ fault: fault.type ?? fault.source ?? 'other', category, localHost: url === 'tauri.localhost', terms: ['callback','reload','tauri','listener','asset','http','IPC','thumbnail','failed','channel','command','scope','ResizeObserver','blocked','CSP','event','unlisten'].filter(k => text.toLowerCase().includes(k.toLowerCase())) }));
      }
    }
    assert.equal(page.faults.length, 0, 'WebView2 CDP observed console, CSP, or runtime faults');
    if (context.phase4 && context.finish) {
      page.close(); // A debugger session must not keep the retiring WebView alive.
      page = null;
      await context.finish({ app, webview });
    }
  } catch (error) {
    failures.push(error);
    if (page?.faults.length) console.error(`webview_cdp_faults=${page.faults.length}`);
  } finally {
    page?.close();
    if (mcpReserved) {
      try { await ports.releaseMcp(); } catch (error) { failures.push(error); }
    }
    try {
      await job.stop();
      if (app) await until('isolated ClipEX PID exited', () => !pidAlive(app), 3000);
      if (webview) await until('isolated WebView2 PID exited', () => !pidAlive(webview), 3000);
      await until('owned CDP and MCP sockets closed', async () => {
        const roles = [[ports.cdp, webview], [ports.mcp, app]];
        for (const [port, pid] of roles) if ((await listeners(port)).some(([, owner]) => owner === pid)) return false;
        return true;
      }, 5000);
    } catch (error) { failures.push(error); }
  }
  if (failures.length) throw new AggregateError(failures, 'STEP 13-C isolated Release failed');
  return { ...evidence, appPid: app, browserPid: webview, consoleErrors: 0, warnings: 0,
    cspViolations: 0, unhandledExceptions: 0, jobRemaining: 0 };
}

async function filesBelow(root, current = root) {
  const files = [];
  for (const entry of await readdir(current, { withFileTypes: true })) {
    const path = join(current, entry.name);
    assert(!entry.isSymbolicLink(), `Unexpected symlink in isolated storage: ${relative(root, path)}`);
    if (entry.isDirectory()) files.push(...await filesBelow(root, path));
    else if (entry.isFile()) files.push(path);
  }
  return files;
}

export async function scanStorage(root, token, live = false) {
  assert(typeof token === 'string' && /^[A-Za-z0-9_-]{43}$/.test(token), 'Missing isolated token for storage audit');
  const data = join(root, 'data');
  const libraryDb = join(data, 'library.db');
  const config = join(data, 'config.json');
  const mcpConfig = join(data, 'mcp-private', 'mcp_config.json');
  const tokenBlob = join(data, 'mcp-private', 'mcp_token.dpapi');
  // Scan the live app DB and any sidecars before shutdown can checkpoint them.
  // WebView2 may lock its own profile files until shutdown; audit that tree afterward.
  const scope = live ? data : root;
  const files = await filesBelow(scope);
  const sqlite = files.filter((path) => /\.(?:db|sqlite3?)(?:-(?:wal|shm|journal))?$/i.test(path));
  const json = files.filter((path) => /\.json(?:\.tmp)?$/i.test(path));
  assert(sqlite.includes(libraryDb) && json.includes(config) && json.includes(mcpConfig) && files.includes(tokenBlob),
    'Expected isolated DB, settings, and token blob were not all created');
  const utf16 = Buffer.from(token, 'utf16le');
  const needles = [Buffer.from(token), utf16, Buffer.from(utf16).swap16(), Buffer.from(token, 'base64url')];
  for (const path of new Set([...sqlite, ...json, tokenBlob])) {
    const bytes = await readFile(path);
    assert(!needles.some((needle) => bytes.includes(needle)), `Plaintext MCP token in ${relative(root, path)}`);
    if (path === tokenBlob) assert(bytes.length > 32, 'Token blob is shorter than a protected credential');
    if (json.includes(path) && !relative(data, path).startsWith('..')) {
      let value;
      try { value = JSON.parse(bytes.toString('utf8')); }
      catch { throw new Error(`Could not parse app JSON: ${relative(root, path)}`); }
      assert(!JSON.stringify(value).includes(token), `Decoded plaintext MCP token in ${relative(root, path)}`);
    }
  }
  const db = await readFile(libraryDb);
  assert(db.subarray(0, 16).equals(Buffer.from('SQLite format 3\0')), 'Incorrect SQLite header');
  return { sqliteFiles: sqlite.length, jsonFiles: json.length, tokenBlobScanned: true, plaintextHits: 0 };
}
