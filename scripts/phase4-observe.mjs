// 职责：旁观离线夹具的回执、真实点击次数与按钮变化；不向站点发送输入。
// 输入：已校验归属的隔离 CDP、常量页面及唯一临时目标目录。
// 输出：有界枚举诊断；不导出消息载荷、密钥、令牌或真实数据。
import assert from 'node:assert/strict';
import { readdir } from 'node:fs/promises';
import { join } from 'node:path';

function attach(expected) {
  if (location.href !== expected || window.__phase4Observation) return false;
  const record = { clicks: 0, jobs: [], challenges: 0 };
  Object.defineProperty(window, '__phase4Observation', { value: record });
  window.addEventListener('click', e => { if (e.isTrusted) record.clicks++; }, true);
  window.chrome.webview.addEventListener('message', e => {
    if (typeof e.data !== 'string' || e.data.length > 16384) return;
    try {
      // Diagnostic observation of framing only; production verifies authenticity independently.
      const { payload } = JSON.parse(e.data.slice(88));
      if (payload.kind === 'challenge') record.challenges++;
      const state = payload.status?.state;
      if (payload.kind === 'job' && ['accepted','downloading','saved','failed'].includes(state) && record.jobs.length < 16) record.jobs.push(state);
    } catch { /* Ignore non-protocol frames. */ }
  });
  return true;
}

export async function observeWitness(remote, sample, root, previousCount) {
  const read = async expression => (await remote.send('Runtime.evaluate', { expression, userGesture: false, returnByValue: true })).result.value;
  assert.equal(await read(`(${attach})(${JSON.stringify(sample.page)})`), true);
  let filedAt, nextCheck = 0;
  return {
    async snapshot(b, old) {
      if (!old || b.nodeId !== old.nodeId || b.text !== old.text || b.disabled !== old.disabled) {
        console.log(JSON.stringify({ site: sample.id, button: !b.nodeId ? 'absent' : ['↓ 保存','下载中…','✓ 已保存'].includes(b.text) ? b.text : 'other', disabled: b.disabled, replaced: Boolean(b.nodeId && old?.nodeId && b.nodeId !== old.nodeId) }));
      }
      if (Date.now() >= nextCheck) {
        nextCheck = Date.now() + 500;
        if ((await readdir(join(root, 'FixtureLibrary', 'Saved'))).length > previousCount) filedAt ??= Date.now();
        if (filedAt && Date.now() - filedAt > 10000 && b.text !== '✓ 已保存') throw Error('File published without on-button confirmation');
      }
    },
    async report() {
      const snapshot = await read('window.__phase4Observation ?? null');
      console.log(JSON.stringify({ site: sample.id, renderer: snapshot ?? 'document_changed' }));
    },
  };
}
