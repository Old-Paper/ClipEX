// 职责：验证撤销历史、焦点保护、二维导航和回收确认。
// 输入：合成操作、键盘事件和可控异步结果。
// 输出：Node 可复现断言，不操作真实剪贴板或文件。
import assert from 'node:assert/strict';
import test from 'node:test';
import { createUndoStack } from '../src/lib/undoStack.ts';
import { hotkey, gridTarget, confirmTrash } from '../src/lib/hotkeyMap.ts';

const action = (label) => ({ label, undo: async () => {}, redo: async () => {} });
test('history retains 30 steps and a new edit cuts the redo branch', async () => {
  const stack = createUndoStack();
  stack.enter(0);
  for (let i = 0; i < 31; i++) stack.record(0, action(String(i)));
  for (let i = 30; i > 0; i--) assert.equal((await stack.replay(0, 'undo')).label, String(i));
  assert.equal(await stack.replay(0, 'undo'), null);
  assert.equal((await stack.replay(0, 'redo')).label, '1');
  stack.record(0, action('branch'));
  assert.equal(await stack.replay(0, 'redo'), null);
});
test('failure retains entry and in-flight undo cannot cross scopes', async () => {
  const stack = createUndoStack();
  stack.enter(1);
  let release;
  stack.record(1, { label: 'pending', undo: () => new Promise(resolve => { release = resolve; }) });
  const first = stack.replay(1, 'undo');
  assert.equal(await stack.replay(1, 'undo'), null);
  stack.enter(2);
  release();
  assert.equal(await first, null);
  stack.record(2, { label: 'fail', undo: async () => { throw new Error('conflict'); } });
  await assert.rejects(stack.replay(2, 'undo'), /conflict/);
  assert.deepEqual(stack.counts(), { undo: 1, redo: 0, busy: false });
});
test('editing preserves native undo and copy; ragged grid navigation stays in bounds', () => {
  for (const key of ['z', 'c', 'a', 'Delete', 'ArrowLeft']) assert.equal(hotkey({key, ctrlKey:true}, true), undefined);
  assert.equal(hotkey({key:'Z', ctrlKey:true, shiftKey:true}, false), 'redo');
  assert.equal(gridTarget(3, 6, 4, 'ArrowDown'), 5);
  assert.equal(gridTarget(4, 6, 4, 'ArrowLeft'), 4);
  assert.equal(gridTarget(1, 6, 1, 'ArrowRight'), 1);
});
test('only a confirmed trash action submits, Shift+Delete never submits', async () => {
  let prompts = 0, submits = 0;
  const approve = text => { prompts++; assert.match(text, /3/); return true; };
  const submit = async () => { submits++; };
  assert.equal(await confirmTrash(hotkey({key:'Delete', shiftKey:true}, false), 3, approve, submit), false);
  assert.equal(await confirmTrash('trash', 3, () => false, submit), false);
  assert.equal(await confirmTrash('trash', 3, approve, submit), true);
  assert.equal(prompts, 1);
  assert.equal(submits, 1);
});
