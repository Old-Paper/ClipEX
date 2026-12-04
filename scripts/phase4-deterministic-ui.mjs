// 职责：仅在已验明归属的离线夹具页面上驱动 CDP 受信鼠标及卡片重渲染。
// 输入：密封 fixture 握手后的隔离 WebView2、固定 URL、真实探针与签名回执。
// 输出：按钮/脱离 hover 回执可见性、禁用属性、稳定的作业枚举与资产身份。
import assert from 'node:assert/strict';
import { until } from './smoke-step12d-cdp.mjs';
import { samples } from './phase4-evidence.mjs';

const selectors = {
  myinstants: { card: '.instant', hover: null, control: 'sound' },
  pinterest: { card: '[data-test-id="pin"]', hover: '[data-test-id="pin"] img', control: 'pin' },
};
const text = { idle: '↓ 保存', saving: '保存中…', saved: '✓ 已保存', duplicate: '✓ 已在库中', failed: '保存失败，重试' };
const disabled = new Set(['saving', 'saved', 'duplicate']);

function visit(node, rootType = '', current = null, result = []) {
  const attrs = new Map();
  for (let i = 0; i < (node.attributes?.length ?? 0); i += 2) attrs.set(node.attributes[i], node.attributes[i + 1]);
  if (attrs.has('data-clipex-control')) {
    current = { control: attrs.get('data-clipex-control'), state: attrs.get('data-clipex-state'),
      label: attrs.get('aria-label'), host: node.backendNodeId, button: null, statusText: null };
    result.push(current);
  }
  if (current && rootType === 'closed') {
    const caption = () => (node.children ?? []).map(c => c.nodeValue).join('');
    if (node.nodeName === 'BUTTON') current.button = { nodeId: node.nodeId, text: caption(), disabled: attrs.has('disabled') };
    if (attrs.get('role') === 'status') current.statusText = caption();
  }
  for (const child of node.children ?? []) visit(child, rootType, current, result);
  for (const child of node.shadowRoots ?? []) visit(child, child.shadowRootType, current, result);
  return result;
}

function record(page) {
  if (location.href !== page || window.__phase4Deterministic) return false;
  const evidence = { clicks: 0, jobs: [] };
  Object.defineProperty(window, '__phase4Deterministic', { value: evidence });
  window.addEventListener('click', e => { if (e.isTrusted) evidence.clicks++; }, true);
  window.chrome.webview.addEventListener('message', e => {
    if (typeof e.data !== 'string' || e.data.length > 16384) return;
    try {
      // Diagnostic only. Visible controls prove the production verifier accepted the frames.
      const { payload } = JSON.parse(e.data.slice(88));
      const { state, request_id: request, asset_id: asset, code } = payload.status ?? {};
      if (payload.kind === 'job' && ['accepted', 'downloading', 'saved', 'failed', 'duplicate'].includes(state) && evidence.jobs.length < 32) {
        evidence.jobs.push({ state, request, asset, code });
      }
    } catch { /* Not a receipt. */ }
  });
  return true;
}

export async function deterministicUi(remote, sample) {
  assert(samples.includes(sample), 'CDP input is limited to the two fixed Phase 4 fixture pages');
  const { card, hover, control } = selectors[sample.id];
  // The general helper sets userGesture; our observation and DOM recycling must not do that.
  const read = async (fn, ...args) => {
    const expression = `(${fn})(${[sample.page, ...args].map(x => JSON.stringify(x)).join(',')})`;
    const output = await remote.send('Runtime.evaluate', { expression, userGesture: false, returnByValue: true });
    assert(!output.exceptionDetails, `fixture renderer evaluation failed (${sample.id})`);
    return output.result.value;
  };
  await until(`observe new ${sample.id} fixture`, () => read(record));
  const checkPage = () => read(page => location.href === page);
  const mouse = async (type, point, button) => {
    assert.equal(await checkPage(), true);
    await remote.send('Input.dispatchMouseEvent', { type, ...point, ...(button ? { button, clickCount: 1 } : {}) });
  };
  const controls = async kind => visit((await remote.send('DOM.getDocument', { depth: -1, pierce: true })).root).filter(x => x.control === kind);
  return {
    async ready() {
      if (!hover) return;
      const point = await until('rendered fixture Pin', () => read((page, sel) => {
        if (location.href !== page) return false;
        const item = document.querySelector(sel);
        if (!item?.complete || !item.naturalWidth) return false;
        const r = item.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        return (document.elementFromPoint(x, y) === item || item.contains(document.elementFromPoint(x, y))) && { x, y };
      }, hover));
      await mouse('mouseMoved', point);
    },
    async state(state, replacedHost = null, kind = control) {
      let last;
      return until(`${sample.id} ${kind} restored as ${state}`, async () => {
        const found = await controls(kind);
        assert(found.length <= 1, `${sample.id}: overlapping ${kind} controls`);
        last = found[0];
        const caption = state === 'failed' && kind === 'pin-receipt' ? '保存失败：' : text[state];
        return last && last.host !== replacedHost && last.state === state && last.label?.startsWith(caption) &&
          (kind === 'pin-receipt' || (last.button?.text === text[state] && last.button.disabled === disabled.has(state))) && last;
      }, 10000).catch(error => { throw Error(`${error.message}; last=${JSON.stringify(last)}`); });
    },
    async click(state) {
      const current = await this.state(state);
      const { model: { border } } = await remote.send('DOM.getBoxModel', { nodeId: current.button.nodeId });
      const x = (border[0] + border[4]) / 2, y = (border[1] + border[5]) / 2;
      const within = await read((page, x, y, kind) => {
        if (location.href !== page || x < 0 || x >= innerWidth || y < 0 || y >= innerHeight) return false;
        const hit = document.elementFromPoint(x, y);
        return hit?.closest(`[data-clipex-control="${kind}"]`) != null;
      }, x, y, control);
      assert(within, `${sample.id}: ${state} button not hit-testable`);
      await mouse('mousePressed', { x, y }, 'left');
      await mouse('mouseReleased', { x, y }, 'left');
    },
    async rerender() {
      assert.equal(await read((page, sel) => {
        if (location.href !== page) return false;
        const node = document.querySelector(sel);
        if (!node || document.querySelectorAll(sel).length !== 1) return false;
        const replacement = node.cloneNode(true);
        for (const stale of replacement.querySelectorAll('[data-clipex-control]')) stale.remove();
        node.replaceWith(replacement);
        return !node.isConnected;
      }, card), true);
      if (hover) {
        // Force departure before re-hover, including when the new image kept its old rect.
        await mouse('mouseMoved', { x: 1, y: 1 });
        await until('Pin float hidden away from card', () => read((page, kind) => {
          const host = document.querySelector(`[data-clipex-control="${kind}"]`);
          return location.href === page && !host?.getClientRects().length;
        }, control));
        await this.ready();
      }
    },
    async leavePin(state, replacedHost = null) {
      assert(hover);
      await mouse('mouseMoved', { x: 1, y: 1 });
      await until('Pin float hidden away from card', () => read((page, kind) => {
        const host = document.querySelector(`[data-clipex-control="${kind}"]`);
        return location.href === page && !host?.getClientRects().length;
      }, control));
      const receipt = await this.state(state, replacedHost, 'pin-receipt');
      const { model: { border } } = await remote.send('DOM.getBoxModel', { backendNodeId: receipt.host });
      assert(border[2] > border[0] && border[5] > border[1], 'Pin receipt must be visible away from hover');
      return receipt;
    },
    trace: () => read(page => location.href === page && window.__phase4Deterministic),
  };
}
