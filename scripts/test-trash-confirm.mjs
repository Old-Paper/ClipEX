// 职责：验证回收站确认不再依赖被 ACL 拒绝的原生 window.confirm。
// 输入：应用内确认存储与 hotkeyMap 的回收提交流程。
// 输出：确认/取消/替换三个分支的断言，失败即抛出。
import test from 'node:test';
import assert from 'node:assert/strict';
import { confirmTrashAction, settleTrashPrompt } from '../src/lib/trashPrompt.ts';
import { confirmTrash } from '../src/lib/hotkeyMap.ts';

test('a pending trash confirmation settles true and submits once', async () => {
  let submits = 0;
  const pending = confirmTrash('trash', 2, confirmTrashAction, async () => { submits++; });
  settleTrashPrompt(true);
  assert.equal(await pending, true);
  assert.equal(submits, 1);
});

test('cancelling settles false and never submits', async () => {
  let submits = 0;
  const pending = confirmTrash('trash', 2, confirmTrashAction, async () => { submits++; });
  settleTrashPrompt(false);
  assert.equal(await pending, false);
  assert.equal(submits, 0);
});

test('a new request rejects the pending one instead of hanging or auto-approving', async () => {
  const first = confirmTrashAction('first');
  const second = confirmTrashAction('second');
  assert.equal(await first, false);
  settleTrashPrompt(true);
  assert.equal(await second, true);
});

test('settling with nothing pending is a no-op', () => {
  settleTrashPrompt(true);
  settleTrashPrompt(false);
});

test('Shift+Delete never opens a confirmation', async () => {
  let prompts = 0;
  const result = await confirmTrash('noDelete', 3, () => { prompts++; return true; }, async () => {});
  assert.equal(result, false);
  assert.equal(prompts, 0);
});
