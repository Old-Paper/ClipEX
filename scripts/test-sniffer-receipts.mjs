// 职责：验证真实 WebCrypto 对宿主回执格式、完整性和代次的拒绝边界。
// 输入：生产装配脚本、离线签名机、有界的合成消息。
// 输出：无网络的 fail-closed 与重放回归，不模拟真实用户输入。
import assert from 'node:assert/strict';
import test from 'node:test';
import { browser } from './sniffer-test-support.mjs';

const page = 'https://example.test/';
const challenge = (nav_nonce) => ({ v: 2, tab_id: 'mock-tab', kind: 'challenge', page, nav_nonce });

test('仅签名原始字节生效；重复和乱序不重置握手', async () => {
  const b = await browser(page, { auto: false });
  const older = b.packet(challenge('first')), newer = b.packet(challenge('second'));
  await b.deliver(challenge('bare'));
  await b.deliver(newer + ' '); // 合法 JSON 加空格，语义不变但签名不得通过。
  await b.deliver('x'.repeat(16385));
  assert.equal(b.messages.length, 0);
  await b.deliver(newer);
  await b.deliver(newer);
  await b.deliver(older);
  assert.deepEqual(b.messages.map(m => [m.kind, m.nav_nonce]), [['hello', 'second']]);
});

test('同控制器重新加载同址，前一文档的 ready 即使签名正确也不能授权', async () => {
  const prev = await browser(page);
  const current = await browser(page, { auto: false });
  const oldHello = prev.messages[0];
  await current.incoming(challenge('new-nav'));
  await current.incoming({ v: 2, tab_id: 'mock-tab', kind: 'ready', doc_id: oldHello.doc_id,
    nav_nonce: oldHello.nav_nonce, epoch: 'old-epoch', quick_enabled: true });
  current.resources({ name: 'https://example.test/media.jpg', startTime: 1 });
  current.drain();
  assert.deepEqual(current.messages.map(m => m.kind), ['hello']);
});
