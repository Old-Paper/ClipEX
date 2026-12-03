// 职责：管理同哈希 Release 的隔离会话、WebView2 检查及本地文件审计。
// 输入：调用脚本分配的临时根、PowerShell 解释器和合成测试密钥。
// 输出：正常退出、Job 进程归零、WebView2 无异常及数据库/配置泄密检查。
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { readFile, readdir, unlink, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { delimiter, dirname, join, relative } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { browserPid, pageSession, pidAlive, until } from './smoke-step12d-cdp.mjs';

// The client, loopback mock and leak checks share one fresh, in-memory fixture per Node run.
export const secret = randomBytes(24).toString('hex');
export const tail = secret.slice(-4);
export const rootName = 'FixtureLibrary';
export const note = '手写备注：保持原样，不采纳模型文字。\n第二行  保留双空格。';

export function scrub(value) {
  return String(value).replaceAll(secret, '[synthetic key redacted]');
}

export function listen(server) {
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve(server.address().port));
  });
}

const script = fileURLToPath(new URL('./smoke-step13a.ps1', import.meta.url));

function startJob({ root, launcher, hash, ffmpeg, ffprobe }, port) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(WEBVIEW2_|CLIPEX_|(?:HTTP|HTTPS|ALL|NO)_PROXY$|PATH$|(?:LOCAL)?APPDATA$)/i.test(key)));
  const system = process.env.SystemRoot ?? process.env.WINDIR;
  assert(system, 'Missing Windows system directory');
  Object.assign(env, {
    CLIPEX_MEDIA_SMOKE_ROOT: root,
    CLIPEX_AI_SMOKE: '1',
    CLIPEX_HOST_SMOKE_CDP: String(port),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    LOCALAPPDATA: join(root, 'local'),
    APPDATA: join(root, 'roaming'),
    Path: [dirname(ffprobe), dirname(ffmpeg), join(system, 'System32')].join(delimiter),
    HTTP_PROXY: 'http://127.0.0.1:1',
    HTTPS_PROXY: 'http://127.0.0.1:1',
    ALL_PROXY: 'http://127.0.0.1:1',
    NO_PROXY: '127.0.0.1,tauri.localhost,asset.localhost,ipc.localhost',
  });
  const child = spawn(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
    '-File', script, '-JobChild', '-ExpectedSha256', hash], { env, windowsHide: true });
  let stdout = '', stderr = '', spawnError;
  child.stdout.setEncoding('utf8').on('data', (part) => { stdout += part; });
  child.stderr.setEncoding('utf8').on('data', (part) => { stderr += part; });
  child.once('error', (error) => { spawnError = error; });
  let ended = false;
  const done = new Promise((resolve) => child.once('close', (code) => { ended = true; resolve(code); }));
  const signal = join(root, 'stop-job');
  return {
    async ready() {
      const outcome = await until('Job-assigned ClipEX PID', () =>
        Number(/^APP_PID=(\d+)\s*$/m.exec(stdout)?.[1]) || (ended ? 'ended' : false));
      assert.notEqual(outcome, 'ended', scrub(stderr || spawnError || stdout));
      return outcome;
    },
    async stop() {
      let code;
      try {
        if (!ended) await writeFile(signal, 'stop\n', { flag: 'wx' });
        code = await Promise.race([done, delay(20000, null, { ref: false })]);
      } finally {
        if (!ended) child.kill(); // Closing the controller's Job handle also kills its assigned tree.
        await done;
        await unlink(signal).catch((error) => { if (error.code !== 'ENOENT') throw error; });
      }
      if (stdout.trim()) console.log(scrub(stdout.trim()));
      assert.equal(code, 0, scrub(stderr || spawnError || 'Job controller failed to stop normally'));
      assert.equal(stderr.trim(), '', scrub(stderr));
      assert.match(stdout, /^APP_EXIT=0\s*$/m, 'isolated ClipEX exited abnormally');
      assert.match(stdout, /^FORCED_CLEANUP=0\s*$/m, 'isolated ClipEX needed forced cleanup');
      assert.match(stdout, /^JOB_REMAINING=0\s*$/m);
    },
  };
}

export async function runIsolated(context, label, task) {
  const reservation = createServer();
  const port = await listen(reservation);
  await new Promise((resolve, reject) => reservation.close((error) => error ? reject(error) : resolve()));
  const job = startJob(context, port);
  let app, webview, page, evidence;
  const failures = [];
  try {
    app = await job.ready();
    page = await pageSession(port, (target) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(target.url), label);
    await page.wait('ClipEX host title', () => document.title === 'ClipEX');
    webview = await browserPid(port);
    assert.notEqual(app, webview);
    evidence = await task(page);
    await delay(200);
    assert.equal(page.faults.length, 0, scrub(JSON.stringify(page.faults)));
  } catch (error) {
    failures.push(error);
    if (page) {
      const snapshot = await page.eval(() => document.body.innerText.slice(0, 2100)).catch(() => null);
      if (snapshot) console.error(`${label} last rendered text: ${scrub(snapshot)}`);
      if (page.faults.length) console.error(`${label} CDP faults: ${scrub(JSON.stringify(page.faults))}`);
    }
  } finally {
    page?.close();
    try {
      await job.stop();
      if (app) await until('ClipEX PID exited', () => !pidAlive(app), 3000);
      if (webview) await until('WebView2 browser PID exited', () => !pidAlive(webview), 3000);
    } catch (error) { failures.push(error); }
  }
  if (failures.length) throw new AggregateError(failures, `${label} failed`);
  return { ...evidence, appPid: app, browserPid: webview, cdpFaults: 0, jobRemaining: 0 };
}

async function filesBelow(root, current = root) {
  const entries = await readdir(current, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const path = join(current, entry.name);
    assert(!entry.isSymbolicLink(), `Unexpected symlink in isolated data: ${relative(root, path)}`);
    if (entry.isDirectory()) files.push(...await filesBelow(root, path));
    else if (entry.isFile()) files.push(path);
  }
  return files;
}

export async function scanStorage(root) {
  const data = join(root, 'data');
  const files = await filesBelow(data);
  const sqlite = files.filter((path) => /\.(?:db|sqlite3?)(?:-(?:wal|shm|journal))?$/i.test(path));
  const configs = files.filter((path) => /\.json(?:\.tmp)?$/i.test(path));
  assert(sqlite.includes(join(data, 'library.db')), 'Isolation DB was not created');
  assert(configs.includes(join(data, 'config.json')), 'Isolation config was not created');
  for (const path of [...sqlite, ...configs]) {
    const bytes = await readFile(path);
    for (const encoding of ['utf8', 'utf16le', 'utf16be']) {
      // Check physical pages and sidecars, not just query-visible rows; JSON paths also get parsed below.
      const needle = Buffer.from(secret, encoding === 'utf16be' ? 'utf16le' : encoding);
      if (encoding === 'utf16be') needle.swap16();
      assert(!bytes.includes(needle), `Complete key in ${relative(data, path)} (${encoding})`);
    }
    if (configs.includes(path)) {
      const json = JSON.parse(bytes.toString('utf8'));
      assert(!JSON.stringify(json).includes(secret), `Complete key in parsed ${relative(data, path)}`);
    }
  }
  const db = await readFile(join(data, 'library.db'));
  assert(db.subarray(0, 16).equals(Buffer.from('SQLite format 3\0')), 'Incorrect SQLite header');
  return { sqliteFiles: sqlite.length, configJsonFiles: configs.length, plaintextHits: 0 };
}

export async function fixtureDigests(root) {
  const path = join(root, rootName);
  const names = (await readdir(path)).sort();
  assert.deepEqual(names, ['fixture-audio.wav', 'fixture-image.png', 'fixture-queue.png', 'fixture-video.mp4']);
  return Promise.all(names.map(async (name) => createHash('sha256').update(await readFile(join(path, name))).digest('hex')));
}
