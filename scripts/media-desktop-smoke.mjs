// 职责：独立准备、运行和回收真实 Release 的缺引擎/附带侧车两个对照。
// 输入：模式、指定 Release 及 SHA-256、制样工具和审核过的侧车目录。
// 输出：真实长路径素材、WebView2 UI/解码证据和 Job/TEMP 清理记录。
import assert from 'node:assert/strict';
import { createHash, randomUUID } from 'node:crypto';
import { constants } from 'node:fs';
import { copyFile, cp, lstat, mkdir, readFile, readdir, realpath, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, isAbsolute, join, resolve } from 'node:path';
import { runIsolated } from './smoke-step13c-runtime.mjs';
import { createSamples } from './media-desktop-fixtures.mjs';
import { exercise } from './media-desktop-ui.mjs';

const [mode, exe, hash, encoder, probe, bundle] = process.argv.slice(2);
assert(['negative', 'positive', 'preflight'].includes(mode), 'mode: negative|positive|preflight');
assert.equal(process.platform, 'win32');
assert([exe, encoder, probe].every(path => path && isAbsolute(path)), 'need absolute Release and fixture tool paths');
assert(/^[a-f\d]{64}$/i.test(hash), 'need reviewed Release SHA-256');
if (mode === 'positive') assert(bundle && isAbsolute(bundle) && basename(bundle) === 'media-lgpl', 'need audited media-lgpl directory');
const digest = async path => createHash('sha256').update(await readFile(path)).digest('hex');
assert.equal(await digest(exe), hash.toLowerCase());
const temp = await realpath(tmpdir());
const root = join(temp, `clipex-step11a-${randomUUID()}`);
const launcher = join(process.env.SystemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');

async function checkTree(path) {
  const stat = await lstat(path);
  assert(!stat.isSymbolicLink(), `unexpected link: ${path}`);
  if (stat.isDirectory()) for (const name of await readdir(path)) await checkTree(join(path, name));
  else assert(stat.isFile());
}

await mkdir(root);
try {
  const target = join(root, 'ClipEX.exe');
  await copyFile(exe, target, constants.COPYFILE_EXCL);
  assert.equal(await digest(target), hash.toLowerCase());
  console.log(`mode=${mode} release_sha256=${hash}`);
  const { library, samples } = await createSamples(root, encoder, probe);
  console.log('samples=' + JSON.stringify(samples));
  if (mode === 'positive') {
    await checkTree(bundle);
    const dest = join(root, 'sidecar', 'media-lgpl');
    await cp(bundle, dest, { recursive: true, force: false, errorOnExist: true });
    const { files } = JSON.parse(await readFile(new URL('../src-tauri/media-sidecar.lock.json', import.meta.url), 'utf8'));
    for (const [name, expected] of Object.entries(files).filter(([n]) => /\.(exe|dll)$/i.test(n))) {
      const sha = await digest(join(dest, name));
      assert.equal(sha, expected, `not a pinned runtime file: ${name}`);
      if (name.endsWith('.exe')) console.log(`${name}_sha256=${sha}`);
    }
  }
  for (const name of ['data', 'roaming', 'local', 'webview']) await mkdir(join(root, name));
  const result = await runIsolated({ root, hash, launcher, systemPathOnly: true }, async page => {
    try { return await exercise(page, { root, library, mode }); }
    catch (error) {
      console.error('ui_diagnostic=' + JSON.stringify(await page.eval(() => document.body.innerText.slice(-3000)).catch(() => null)));
      if (page.faults.length) console.error('faults=' + JSON.stringify(page.faults.map(f => f.type ?? f.source ?? 'exception')));
      throw error;
    }
  });
  for (const sample of samples) assert.equal(await digest(join(library, sample.name)), sample.sha256);
  console.log('original_hashes_unchanged=true');
  console.log('desktop=' + JSON.stringify(result));
  assert.equal(await digest(exe), hash.toLowerCase());
} finally {
  assert.equal(await realpath(root), resolve(root));
  assert.equal(dirname(root), temp);
  assert(/^clipex-step11a-[0-9a-f-]{36}$/.test(basename(root)));
  await checkTree(root);
  await rm(root, { recursive: true, maxRetries: 20, retryDelay: 100 });
  await assert.rejects(lstat(root), { code: 'ENOENT' });
  console.log('temp_root_removed=true');
}
