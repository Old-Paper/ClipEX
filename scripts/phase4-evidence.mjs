// 职责：只读观察真实保存反馈、唯一落盘、数据库卡片和版权来源。
// 输入：封闭 Shadow 控件的 CDP DOM 快照、库 ID 和本地合成字节。
// 输出：不含绝对路径的 SHA、索引身份、介质探测与来源比对证据。
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { until } from './smoke-step12d-cdp.mjs';
import { invoke } from './phase4-ui.mjs';

export const samples = [
  { id: 'myinstants', page: 'https://www.myinstants.com/en/index/us/', label: '保存音效到 ClipEX', kind: 'audio', source: 'phase4-chime.mp3', extension: '.mp3' },
  { id: 'pinterest', page: 'https://www.pinterest.com/', label: '保存 Pin 到 ClipEX', kind: 'image', source: 'phase4-pin.jpg', extension: '.jpg' },
];
const sha = bytes => createHash('sha256').update(bytes).digest('hex');

function walk(node, inside = false, result = []) {
  const attrs = new Map();
  for (let i = 0; i < (node.attributes?.length ?? 0); i += 2) attrs.set(node.attributes[i], node.attributes[i + 1]);
  if (inside && node.nodeName === 'BUTTON') result.push({ label: attrs.get('aria-label'), nodeId: node.backendNodeId, disabled: attrs.has('disabled'),
    text: (node.children ?? []).map(c => c.nodeValue).join('') });
  for (const child of node.children ?? []) walk(child, inside, result);
  for (const child of node.shadowRoots ?? []) walk(child, child.shadowRootType === 'closed', result);
  return result;
}

export async function waitButton(observer, sample, wanted, timeout = 20000, snapshot) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    const { root } = await observer.send('DOM.getDocument', { depth: -1, pierce: true });
    const found = walk(root).filter(b => b.label === sample.label);
    assert(found.length <= 1, 'duplicate quick control');
    const b = found[0];
    const current = b ?? { controls: walk(root).length };
    if (snapshot) await snapshot(current, last);
    last = current;
    if (b?.text.includes('失败')) throw Error(`${sample.id}: real save reported failure`);
    if (b?.text === wanted && b.disabled === (wanted === '✓ 已保存')) return;
    await delay(250);
  }
  throw Error(`${sample.id}: missing ${wanted} feedback (${JSON.stringify(last)})`);
}

export async function verifySave(host, root, rootId, sample, previous, feedback = '✓ 已保存') {
  const dir = join(root, 'FixtureLibrary', 'Saved');
  const names = await readdir(dir);
  assert.equal(names.length, previous.length + 1, 'unexpected publication count');
  const fresh = names.filter(name => !previous.includes(name));
  assert.equal(fresh.length, 1);
  assert(fresh[0].toLowerCase().endsWith(sample.extension));
  const bytes = await readFile(join(dir, fresh[0]));
  assert.equal(sha(bytes), sha(await readFile(join(root, sample.source))));
  let last;
  const card = await until(`${sample.id}: exact card and completed media enrichment`, async () => {
    const { items, total } = await invoke(host, 'list_asset_cards', { query: { root_id: rootId, media_type: null, offset: 0, limit: 10 } });
    const record = items.find(item => item.file_name === fresh[0] && item.media_type === sample.kind);
    last = { total, items: items.map(({ file_name, media_type, thumb_status, thumb_rel_path, duration_ms, width, height }) =>
      ({ file_name, media_type, thumb_status, hasThumb: !!thumb_rel_path, duration_ms, width, height })) };
    if (total !== names.length || !record || record.thumb_status !== 'ready' || !record.thumb_rel_path) return false;
    return (sample.kind === 'audio' ? record.duration_ms > 0 : record.width === 320 && record.height === 240) && record;
  }, 30000).catch(error => { throw Error(`${error.message}; ${JSON.stringify(last)}`); });
  const { record, rights_rule } = await invoke(host, 'get_asset_rights', { assetId: card.asset_id });
  assert.equal(rights_rule.effective_badge, 'unverified');
  assert.equal(rights_rule.certificate_verified, false);
  assert.equal(record?.asset_id, card.asset_id);
  assert.equal(record.source_url, sample.page);
  assert.equal(record.license_status, 'unknown');
  assert.equal(record.author_name, '');
  assert.equal(record.certificate_text, '');
  console.log(JSON.stringify({ site: sample.id, file: fresh[0], bytes: bytes.length, sha256: sha(bytes), id: card.asset_id,
    source: record.source_url, license: record.license_status, thumb: card.thumb_status, durationMs: card.duration_ms,
    width: card.width, height: card.height, feedback }));
  return names;
}
