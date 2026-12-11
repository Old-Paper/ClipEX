// 职责：经已授权回环 MCP 的公开端点逐项验证正式版工具登记与写入恢复。
// 输入：隔离库、两段合成音频、已握手客户端和仅用于夹具的桌面 IPC。
// 输出：实测登记集合、六种可撤销批次、原件字节及元数据恢复证据。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { exerciseAiQueue } from './smoke-step13c-matrix-ai.mjs';

async function tree(root, prefix = '') {
  const rows = [];
  for (const entry of await readdir(join(root, prefix), { withFileTypes: true })) {
    const path = prefix ? `${prefix}/${entry.name}` : entry.name;
    if (entry.isDirectory()) rows.push([path, null], ...await tree(root, path));
    else {
      assert(entry.isFile(), 'Unexpected non-ordinary fixture entry');
      const bytes = await readFile(join(root, path));
      rows.push([path, createHash('sha256').update(bytes).digest('hex')]);
    }
  }
  return rows.sort(([a], [b]) => a.localeCompare(b));
}

export async function exerciseMatrix(client, { root, library, rootId, assets, ipc }) {
  const registered = client.tools.map(({ name, inputSchema }) => {
    assert.equal(inputSchema.type, 'object');
    return name;
  }).sort();
  assert.equal(registered.length, 17);
  assert.equal(new Set(registered).size, registered.length);
  const tested = new Set();
  async function call(short, args = {}) {
    const name = `clipex_${short}`;
    assert(registered.includes(name), `Tool missing from live registry: ${name}`);
    const result = await client.call(name, args);
    tested.add(name);
    return result;
  }
  const [bare, dirty] = assets;
  const ids = assets.map(({ id }) => id);
  const args = { root_id: rootId };
  const receipts = await ipc('edit_assets_recorded', {
    assetIds: [bare.id], change: { field: 'tags', add: [], remove: [bare.tag] },
  });
  assert.deepEqual(receipts, [{ asset_id: bare.id,
    before: { field: 'tags', value: [bare.tag] }, after: { field: 'tags', value: [] } }]);
  const cert = 'Synthetic certificate for Step 5';
  await ipc('save_asset_rights', { request: { asset_id: dirty.id, license_status: 'royalty_free',
    source_platform: 'Pixabay', author_name: 'Synthetic Author', source_url: '', source_asset_id: '',
    license_label: '', downloaded_at: null, certificate_text: cert } });
  const detail = async () => {
    const result = await call('get_assets_detail', { asset_ids: ids });
    assert.deepEqual(result.missing, []);
    assert.deepEqual(result.items.map(({ asset_id }) => asset_id), ids);
    assert(!JSON.stringify(result).includes(cert), 'Private certificate in MCP detail');
    return result.items;
  };
  const recent = async () => (await call('list_recent_batches')).items;
  const snap = async () => ({ details: await detail(), tree: await tree(library),
    rights: await Promise.all(ids.map(assetId => ipc('get_asset_rights', { assetId }))) });
  const baseline = await snap();
  assert.equal(baseline.rights[1].record.certificate_text, cert);
  assert.equal(baseline.rights[0].record, null);
  assert.deepEqual(baseline.details[0].tags, []);
  assert.equal(baseline.details[0].has_note, false);
  for (const { name, sha256 } of assets) assert(baseline.tree.some(([path, hash]) => path === `未分类/${name}` && hash === sha256));
  assert.deepEqual(await recent(), []);
  const libs = (await call('list_libraries')).items;
  assert.equal(libs.length, 1);
  assert.equal(libs[0].root_id, rootId);
  assert.equal(libs[0].uncategorized_count, 2);
  assert((await call('list_folders', args)).items.some(f => f.rel_dir === '未分类' && f.direct_count === 2));
  assert.deepEqual((await call('list_tags', args)).items, [{ tag: dirty.tag, asset_count: 1 }]);
  assert.deepEqual((await call('search_assets', { ...args, untagged_only: true })).items.map(a => a.asset_id), [bare.id]);
  const dupes = await call('find_duplicates', { ...args, mode: 'hash' });
  assert.deepEqual(dupes.groups, []);
  const cases = [
    ['batch_tag_assets', { asset_ids: [bare.id], add_tags: ['matrix-tag'] }, 1,
      s => assert.deepEqual(s.details[0].tags, ['matrix-tag'])],
    ['batch_update_assets', { items: [{ asset_id: bare.id, new_name: 'renamed.mp3', rating: 4, note: 'matrix note' }] }, 1,
      s => assert.deepEqual([s.details[0].file_name, s.details[0].rating, s.details[0].note_body], ['renamed.mp3', 4, 'matrix note'])],
    ['batch_fill_rights', { items: [{ asset_id: bare.id, author: 'Synthetic Artist', rights_status: 'royalty_free' }] }, 1,
      s => assert.equal(s.details[0].rights.author, 'Synthetic Artist')],
    ['manage_folders', { ...args, op: 'create', relative_path: 'matrix/child' }, 2,
      s => assert(s.tree.some(([path, bytes]) => path === 'matrix/child' && bytes === null))],
    ['merge_or_rename_tags', { mode: 'rename', source_tag: dirty.tag, target_tag: 'matrix-renamed' }, 1,
      s => assert.deepEqual(s.details[1].tags, ['matrix-renamed'])],
    ['batch_move_assets', { asset_ids: ids, target_rel_dir: 'matrix-move', create_dir_if_missing: true }, 2,
      s => { for (const { name, sha256 } of assets) assert(s.tree.some(([p, h]) => p === `matrix-move/${name}` && h === sha256)); }],
  ];
  for (const [name, payload, count, check] of cases) {
    const journal = await recent();
    const dry = await call(name, { ...payload, dry_run: true });
    assert.equal(dry.dry_run, true);
    assert.equal(dry.affected_count, count);
    assert.equal(dry.batch_id ?? null, null);
    assert.deepEqual(await snap(), baseline, `${name} changed fixture during dry-run`);
    assert.deepEqual(await recent(), journal);
    const batch = await call(name, { ...payload, dry_run: false });
    assert.equal(batch.affected_count, count);
    assert.match(batch.batch_id, /^[a-f0-9-]{36}$/i);
    const applied = await snap();
    check(applied);
    const after = await recent();
    assert.equal(after[0].batch_id, batch.batch_id);
    const undo = { batch_id: batch.batch_id };
    const preview = await call('undo_batch', { ...undo, dry_run: true });
    assert.equal(preview.dry_run, true);
    assert.equal(preview.undone, false);
    assert.deepEqual(await snap(), applied);
    assert.deepEqual(await recent(), after);
    assert.equal((await call('undo_batch', undo)).undone, true);
    assert.equal((await recent())[0].undone, true);
    assert.deepEqual(await snap(), baseline, `${name} did not restore source paths, bytes and metadata`);
  }
  const journal = await recent();
  const deletion = await call('delete_assets', { asset_ids: ids, dry_run: true });
  assert.equal(deletion.would_trash_count, ids.length);
  assert.equal(deletion.index_removed_count, 0);
  assert.deepEqual(await snap(), baseline);
  const ai = await exerciseAiQueue({ call, ipc, root, rootId, assetId: bare.id, snap, baseline });
  const queue = await call('ai_queue_status');
  assert.equal(queue.queue_available, true);
  assert(Number.isInteger(queue.counts.pending));
  assert.deepEqual(await recent(), journal, 'AI must not produce a reversible batch');
  assert.deepEqual([...tested].sort(), registered);
  return { registered, toolsTested: tested.size, reversibleBatches: cases.length, dryRunAndUndoVerified: true,
    sourcePathsBytesAndMetadataRestored: true, ...ai };
}
