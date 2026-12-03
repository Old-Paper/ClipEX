// 职责：在隔离 fixture 上只计数原生握手事件，不干预消息或凭证。
// 输入：已经验证归属的 CDP、当前外部 fixture 及本地主窗工具栏。
// 输出：版本、事件类别与布尔可信标志、当前页面是否已有媒体索引。
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { invoke } from './phase4-ui.mjs';

export async function diagnostics(host, remote, page) {
  const { product } = await remote.send('Browser.getVersion');
  const source = `if (location.href === ${JSON.stringify(page)}) {
    const counts = Object.create(null);
    Object.defineProperty(window, '__phase4Count', { value: counts });
    window.chrome?.webview?.addEventListener('message', event => {
      const kind = event.data?.kind;
      const type = typeof event.data === 'string' ? 'signed_string' : ['challenge','ready','rehandshake'].includes(kind) ? kind : 'other';
      const trusted = event.isTrusted === true ? 'boolean_true' : event.isTrusted === false ? 'boolean_false' : 'absent_or_non_boolean';
      const key = type + '_' + trusted;
      counts[key] = (counts[key] || 0) + 1;
    });
  }`;
  const { identifier } = await remote.send('Page.addScriptToEvaluateOnNewDocument', { source });
  try {
    await host.click('[aria-label="刷新"]');
    for (let i = 0; i < 24; i++) {
      await delay(200);
      const { result } = await remote.send('Runtime.evaluate', { expression: 'window.__phase4Count ?? null', returnByValue: true, userGesture: false });
      if (result.value !== null && i >= 12) {
        assert.equal(typeof result.value, 'object');
        for (const [key,value] of Object.entries(result.value)) {
          assert(/^(challenge|ready|rehandshake|signed_string|other)_(boolean_true|boolean_false|absent_or_non_boolean)$/.test(key));
          assert(Number.isSafeInteger(value) && value >= 0);
        }
        const w = await invoke(host, 'portal_state');
        const view = await invoke(host, 'portal_sniffer_view', { tabId: w.active_tab_id });
        console.log(JSON.stringify({product, events: result.value, active: !!w.active_tab_id, status: w.status,
          samePage: view?.page === page, helloAccepted: !!view?.epoch, items: view?.items.length ?? 0 }));
        return;
      }
    }
    throw Error('Read-only diagnostics unavailable after main-window refresh');
  } finally { await remote.send('Page.removeScriptToEvaluateOnNewDocument', { identifier }); }
}
