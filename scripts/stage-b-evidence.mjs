// 职责：合成媒体、独立写入双端文件并核对只读 SQLite 与素材列表。
// 输入：已验证的 Stage B TEMP 根、预期版本的字节、IPC 卡片与当前挂载根 ID。
// 输出：实际文件名、每版精确字节摘要和只读索引证据；不写入数据库。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstat, mkdir, readFile, readdir, utimes, writeFile } from 'node:fs/promises';
import { basename, dirname, join, normalize } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { until } from './smoke-step12d-cdp.mjs';
import { invoke } from './phase4-ui.mjs';

export const LIB = '00400000-0000-4000-8000-000000000001';
export const PAIR = '00400000-0000-4000-8000-000000000002';
export const sha = bytes => createHash('sha256').update(bytes).digest('hex');
export const markerPath = (original, name) => `${original.slice(0, original.lastIndexOf('/') + 1)}${name}`;
export const variants = ['keep-local', 'keep-remote', 'keep-both'].map(action => ({ action, path: `samples/${action}.wav` }));
// Distinct valid 8kHz mono PCM WAV captures distinguish baseline/local/remote even by size.
const wav = version => {
  const sampleCount = 2000 + 200 * version;
  const bytes = Buffer.alloc(44 + 2 * sampleCount);
  bytes.write('RIFF', 0);
  bytes.writeUInt32LE(bytes.length - 8, 4);
  bytes.write('WAVEfmt ', 8);
  bytes.writeUInt32LE(16, 16);
  bytes.writeUInt16LE(1, 20);
  bytes.writeUInt16LE(1, 22);
  bytes.writeUInt32LE(8000, 24);
  bytes.writeUInt32LE(16000, 28);
  bytes.writeUInt16LE(2, 32);
  bytes.writeUInt16LE(16, 34);
  bytes.write('data', 36);
  bytes.writeUInt32LE(bytes.length - 44, 40);
  for (let n = 0; n < sampleCount; n++) bytes.writeInt16LE((n % (19 + version)) * 100 - 1500, 44 + 2 * n);
  return bytes;
};

export function locations(root) {
  return { exchange: join(root, 'exchange'), alias: join(root, 'remote'), library: join(root, 'library'),
    remote: join(root, 'remote', '_ClipEX_Meta', LIB, 'bisync', PAIR), db: join(root, 'data', 'library.db') };
}

export function windowsKey(path) {
  return normalize(path).replace(/^\\\\\?\\/, '').toLowerCase();
}

export async function fixtureIdentity(page, root, dirs) {
  const paths = await invoke(page, 'runtime_paths');
  assert.equal(windowsKey(paths.thumbs_root_dir), windowsKey(join(root, 'data', 'thumbs')));
  const roots = await invoke(page, 'list_roots');
  assert.equal(roots.length, 1);
  assert.equal(windowsKey(roots[0].display_path), windowsKey(dirs.library));
  const config = await invoke(page, 'get_sync_config');
  assert.equal(config.library_id, LIB);
  assert.equal(config.exchange_pair_id, PAIR);
  assert.equal(windowsKey(config.exchange_dir), windowsKey(dirs.exchange));
  assert(['manual', 'disabled'].includes(config.mode), 'fixture must not run automatically');
  assert.equal(config.has_client_secret, false, 'fixture must not have a real cloud account');
  assert.equal(config.oauth_client_id, null, 'fixture must not have a real cloud account');
  const status = await invoke(page, 'get_sync_status');
  assert.equal(status.account_email, 'offline-stage-b@clipex.invalid');
  assert.equal(status.connected, true);
  assert.equal(status.rclone_available, true);
  for (const [path, entries] of [[dirs.exchange, []], [dirs.alias, ['_ClipEX_Meta']],
    [join(dirs.alias, '_ClipEX_Meta'), []], [dirs.library, []]]) {
    const info = await lstat(path);
    assert(info.isDirectory() && !info.isSymbolicLink());
    assert.deepEqual(await readdir(path), entries, 'unexpected offline fixture layout');
  }
  return roots[0].root_id;
}

function localPath(dir, path) {
  assert(/^[a-z][a-z0-9_-]*\/[a-z][a-z0-9_.-]*\.wav$/i.test(path), 'unexpected fixture media path');
  return join(dir, ...path.split('/'));
}

export async function install(dir, files, { independentWrite = false } = {}) {
  for (const [path, version] of Object.entries(files)) {
    const target = localPath(dir, path);
    await mkdir(dirname(target), { recursive: true });
    if (independentWrite) {
      const info = await lstat(target);
      assert(info.isFile() && !info.isSymbolicLink(), 'divergence requires an established regular baseline');
    }
    await writeFile(target, wav(version), { flag: independentWrite ? 'w' : 'wx' });
    // >1-second differences ensure change detection regardless of filesystem precision.
    const time = new Date(Date.UTC(2025, 0, 1, 0, 0, 4 * version));
    await utimes(target, time, time);
  }
}

export async function fileMap(dir) {
  const map = {};
  const scan = async (path, prefix) => {
    for (const item of await readdir(path, { withFileTypes: true })) {
      assert(!item.isSymbolicLink(), 'unexpected fixture reparse point');
      const file = join(path, item.name);
      const rel = prefix ? `${prefix}/${item.name}` : item.name;
      if (item.isDirectory()) await scan(file, rel);
      else if (item.isFile()) map[rel] = sha(await readFile(file));
      else assert.fail(`unexpected fixture entry: ${rel}`);
    }
  };
  await scan(dir, '');
  return map;
}

const expectedMap = versions => Object.fromEntries(Object.entries(versions).map(([name, version]) => [name, sha(wav(version))]));

export async function assertFiles(dir, versions) {
  const files = await fileMap(dir);
  assert.deepEqual(files, expectedMap(versions));
  return files;
}

export async function assertConflicts(dirs, expected, variants, items, local, remote) {
  const samples = new Set(variants.map(x => x.path));
  assert.equal(items.length, variants.length);
  assert.equal(new Set(items.map(row => row.id)).size, variants.length);
  const pending = { ...expected };
  for (const { relative_path: path, local_name, remote_name, id } of items) {
    assert(samples.delete(path), `Unexpected media conflict: ${path}`);
    assert(/^[a-f\d]{64}$/.test(id), 'invalid stable conflict ID');
    assert.equal(local_name, basename(path).replace(/\.wav$/, '.clipex-conflict-local1.wav'));
    assert.equal(remote_name, basename(path).replace(/\.wav$/, '.clipex-conflict-remote1.wav'));
    delete pending[path];
    pending[markerPath(path, local_name)] = local[path];
    pending[markerPath(path, remote_name)] = remote[path];
  }
  await assertFiles(dirs.exchange, pending);
  await assertFiles(dirs.remote, pending);
  return pending;
}

function indexedRows(dbPath) {
  const db = new DatabaseSync(dbPath, { readOnly: true });
  try {
    db.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=3000;');
    return db.prepare(`SELECT l.asset_id, l.root_id, l.rel_path, l.file_name, l.missing, a.size_bytes, m.media_type
      FROM locations l JOIN assets a USING(asset_id) JOIN media_meta m USING(asset_id) ORDER BY l.rel_path`).all()
      .map(row => ({ ...row, rel_path: row.rel_path.replaceAll('\\', '/') }));
  } finally { db.close(); }
}

export async function assertLibrary(page, dirs, rootId, versions) {
  const expected = Object.keys(versions).sort();
  const files = await assertFiles(dirs.library, versions);
  const rows = await until(`read-only SQLite indexes ${expected.length} exact resolved asset(s)`, () => {
    const results = indexedRows(dirs.db);
    assert.deepEqual(results.map(row => row.rel_path).sort(), expected);
    assert.equal(new Set(results.map(row => row.asset_id)).size, results.length);
    for (const row of results) {
      assert.equal(row.root_id, rootId);
      assert.equal(row.file_name, basename(row.rel_path));
      assert.equal(row.missing, 0);
      assert.equal(row.media_type, 'audio');
      assert.equal(row.size_bytes, wav(versions[row.rel_path]).length);
    }
    return results;
  }, 12000);
  const { total, items } = await invoke(page, 'list_asset_cards', { query: { root_id: rootId, media_type: null, offset: 0, limit: 20 } });
  assert.equal(total, rows.length);
  const cards = items.map(({ asset_id, file_name, media_type }) => ({ asset_id, file_name, media_type })).sort((a, b) => a.file_name.localeCompare(b.file_name));
  assert.deepEqual(cards, rows.map(({ asset_id, file_name, media_type }) => ({ asset_id, file_name, media_type }))) ;
  return { paths: rows.map(row => ({ name: row.rel_path, id: row.asset_id, bytes: row.size_bytes, sha256: files[row.rel_path] })), sqliteRows: rows.length, cardRows: total };
}
