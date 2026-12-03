// 职责：启动已校验的隔离 Release Job、验证 CDP 监听归属并记录控制台和网络。
// 输入：一次性临时根、PowerShell 路径、正式 SHA-256 和回环 Mock URL。
// 输出：可信 CDP 会话、分类诊断和 Job/临时进程退出证据。
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { readdir, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { browserPid, pageSession, pidAlive, until } from './smoke-step12d-cdp.mjs';

const exec = promisify(execFile);
const verifier = fileURLToPath(new URL('./smoke-step12d-hotfix.ps1', import.meta.url));
const shell = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', verifier];

export async function allocateCdpPorts() {
  const servers = [createServer(), createServer()];
  try {
    return await Promise.all(servers.map((server) => new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen(0, '127.0.0.1', () => resolve(server.address().port));
    })));
  } finally {
    await Promise.all(servers.map((server) => new Promise((resolve) => server.close(resolve))));
  }
}

export function startJob({ root, launcher, hash, hostPort, portalPort, mockUrl }) {
  const env = {
    ...process.env,
    CLIPEX_PORTAL_SMOKE_URL: mockUrl,
    CLIPEX_HOST_SMOKE_CDP: String(hostPort),
    CLIPEX_PORTAL_SMOKE_CDP: String(portalPort),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
  };
  const child = spawn(launcher, [...shell, '-JobChild', '-ExpectedSha256', hash], { cwd: root, env, windowsHide: true });
  // Keep the existing kill-on-close controller, without a shell or a detached child.
  let stdout = '', stderr = '', failed, exited = false;
  child.stdout.setEncoding('utf8').on('data', (data) => { stdout += data; });
  child.stderr.setEncoding('utf8').on('data', (data) => { stderr += data; });
  child.once('error', (error) => { failed = error; });
  const done = new Promise((resolve) => child.once('close', (code) => { exited = true; resolve(code); }));
  const appPid = () => Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || false;
  const kill = () => { if (!exited) child.kill(); };
  process.once('exit', kill);
  return {
    ready: () => until('Job-assigned ClipEX PID', () => {
      if (exited) throw Error(stderr || String(failed ?? stdout));
      return appPid();
    }, 30000),
    async stop(browserPids = []) {
      let code;
      try {
        if (!exited) await writeFile(join(root, 'stop-job'), 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(26000, null, { ref: false })]);
      } finally {
        kill();
        await done;
        process.removeListener('exit', kill);
        if (stdout.trim()) console.log(stdout.trim());
        if (stderr.trim()) console.error(stderr.trim());
      }
      const observedPids = [...new Set([appPid(), ...browserPids].filter(Boolean))];
      await until('all observed app/WebView processes gone', () => observedPids.every((pid) => !pidAlive(pid)));
      console.log(`observed_pids_gone=${observedPids.join(',')}`);
      assert.equal(code, 0, stderr || String(failed ?? 'Job controller did not exit cleanly'));
      assert.match(stdout, /^JOB_REMAINING=0\s*$/m);
      assert.match(stdout, /^FORCED_CLEANUP=0\s*$/m);
      assert.match(stdout, /^APP_EXIT=0\s*$/m);
    },
  };
}

export async function attach({ launcher, root, appPid, port, target, label, allowedOrigins }) {
  let lastProbe = '';
  const owner = await until(`${label} CDP is loopback and Job-owned`, async () => {
    const { stdout } = await exec(launcher, [...shell, '-ProbePort', String(port), '-AppPid', String(appPid)],
      { cwd: root, timeout: 10000, windowsHide: true });
    lastProbe = stdout.trim();
    return Number(/^OWNED=(\d+)\s*$/m.exec(stdout)?.[1]) || false;
  }, 25000).catch((error) => { throw Error(`${error.message} (${lastProbe})`, { cause: error }); });
  assert.equal(await browserPid(port), owner, `${label} CDP browser is not the validated listener`);
  const page = await pageSession(port, target, label);
  return {
    page, pid: owner, label,
    async report() {
      const urls = await page.eval(() => [location.href, ...performance.getEntriesByType('resource').map((entry) => entry.name)]);
      const forbidden = urls.filter((value) => {
        const url = new URL(value);
        return ['http:', 'https:'].includes(url.protocol) && !allowedOrigins.includes(url.origin);
      });
      assert.deepEqual(forbidden, [], `${label} requested a non-fixture origin`);
      return diagnostics(label, page.faults);
    },
  };
}

export function diagnostics(label, faults) {
  const result = { warnings: 0, errors: 0, csp: 0, unhandledExceptions: 0 };
  for (const item of faults) {
    if (item.code === 'ContentSecurityPolicyIssue' || item.source === 'security') result.csp++;
    else if (item.exceptionId !== undefined) result.unhandledExceptions++;
    else if (item.type === 'warning' || item.level === 'warning') result.warnings++;
    else result.errors++;
  }
  assert(Object.values(result).every((count) => count === 0), `${label}: ${JSON.stringify({ ...result, faults })}`);
  return result;
}

export async function listFiles(root) {
  const entries = await readdir(root, { withFileTypes: true }).catch((error) => {
    if (error.code === 'ENOENT') return [];
    throw error;
  });
  return (await Promise.all(entries.map((entry) => {
    const path = join(root, entry.name);
    return entry.isDirectory() ? listFiles(path) : [path];
  }))).flat();
}
