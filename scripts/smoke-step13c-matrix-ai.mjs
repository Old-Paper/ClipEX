// 职责：通过真实 MCP 排队合成素材，并以已有回环模型验证识别和清理。
// 输入：隔离桌面 IPC、合成 MP3、MCP 工具与基线快照。
// 输出：空队列预演、单次合成请求、结果读回及清理后的状态证据。
import assert from 'node:assert/strict';
import { until } from './smoke-step12d-cdp.mjs';
import { secret } from './smoke-step13a-runtime.mjs';
import { fixtures, model, startMock } from './smoke-step13b-mock.mjs';

export async function exerciseAiQueue({ call, ipc, root, rootId, assetId, snap, baseline }) {
  const name = 'enqueue_ai_analyze';
  const args = { asset_ids: [assetId] };
  const queue = () => ipc('ai_queue_status');
  const before = await queue();
  await assert.rejects(call(name, args), { toolCode: 'mcp_ai_not_configured' });
  assert.deepEqual(await queue(), before);
  const mock = await startMock(root);
  const config = { enabled: true, provider_kind: 'local', preset: 'custom_or_local', base_url: mock.origin,
    model_id: model, audio_enabled: true, disable_thinking: true, batch_interval_ms: 0 };
  try {
    await ipc('ai_save_config', { update: { ...config, api_key: secret } });
    const initial = await queue();
    assert.deepEqual(await call(name, { ...args, dry_run: true }), { dry_run: true, queued: 1, skipped: 0 });
    assert.deepEqual(await queue(), initial);
    assert.deepEqual(await snap(), baseline);
    assert.equal(mock.requests.length, 0);
    assert.deepEqual(await call(name, args), { dry_run: false, queued: 1, skipped: 0 });
    await until('completed synthetic AI analysis', async () => {
      const q = await queue();
      assert(!q.last_error_code, `AI queue failed: ${q.last_error_code}`);
      return q.completed === 1 && q.pending === 0 && !q.active_asset_id;
    }, 45000);
    assert.equal(mock.errors.length, 0);
    assert.equal(mock.requests.length, 1);
    const record = await ipc('ai_get_asset', { assetId, rootId });
    assert.equal(record.status, 'ready');
    assert.equal(record.summary, fixtures[0].result.summary);
    assert.deepEqual(await call(name, args), { dry_run: false, queued: 0, skipped: 1 });
    // Analysis has no undo batch. The existing asset and queue commands clear its fixture-only effects.
    await ipc('ai_clear_asset', { assetId, rootId });
    await ipc('ai_control_queue', { action: 'cancel' });
    assert.deepEqual(await queue(), before);
    assert.deepEqual(await snap(), baseline);
    return { aiSyntheticRequests: 1, aiQueueAndAssetRestored: true };
  } finally {
    try { await ipc('ai_clear_key'); } finally { await mock.close(); }
  }
}
