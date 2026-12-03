// 职责：验证回环 AI 冒烟使用的随机凭据和存储泄露检测。
// 输入：进程内随机合成凭据和系统临时目录内的最小文件夹具。
// 输出：正常存储通过；原始字节及 JSON 解码后的凭据泄露均被拒绝。
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import test from 'node:test';
import { scanStorage, scrub, secret, tail } from './smoke-step13a-runtime.mjs';

async function storageFixture(t) {
  const temp = await realpath(tmpdir());
  const root = await mkdtemp(join(temp, 'clipex-secret-audit-'));
  assert.equal(dirname(root), temp);
  assert.match(basename(root), /^clipex-secret-audit-[a-z0-9]{6}$/i);
  t.after(() => rm(root, { recursive: true, force: true }));
  const data = join(root, 'data');
  await mkdir(data);
  await writeFile(join(data, 'library.db'), 'SQLite format 3\0');
  await writeFile(join(data, 'config.json'), '{}');
  return { root, data };
}

test('mock credential can be masked and clean isolated storage passes', async (t) => {
  assert(/^[a-f0-9]{48}$/.test(secret), 'Mock credential should be 24 bytes of hex');
  assert(tail === secret.slice(-4), 'Mask suffix must belong to this run');
  assert(scrub(`${secret} ${secret}`) === '[synthetic key redacted] [synthetic key redacted]');
  const { root } = await storageFixture(t);
  assert.deepEqual(await scanStorage(root), { sqliteFiles: 1, configJsonFiles: 1, plaintextHits: 0 });
});

for (const encoding of ['utf8', 'utf16le', 'utf16be']) {
  test(`rejects the mock credential in ${encoding} SQLite sidecar bytes`, async (t) => {
    const { root, data } = await storageFixture(t);
    const payload = Buffer.from(secret, encoding === 'utf16be' ? 'utf16le' : encoding);
    if (encoding === 'utf16be') payload.swap16();
    await writeFile(join(data, 'library.db-wal'), payload);
    await assert.rejects(scanStorage(root), { message: `Complete key in library.db-wal (${encoding})` });
  });
}

test('rejects a JSON-escaped mock credential after decoding', async (t) => {
  const { root, data } = await storageFixture(t);
  const escaped = [...secret].map((char) => `\\u${char.charCodeAt(0).toString(16).padStart(4, '0')}`).join('');
  await writeFile(join(data, 'config.json'), `{"unexpected":"${escaped}"}`);
  await assert.rejects(scanStorage(root), { message: 'Complete key in parsed config.json' });
});
