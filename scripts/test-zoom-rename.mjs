// 职责：校验预览矩阵、网格缩放及原位文件名规则。
// 输入：模拟视口、滚轮、键盘、偏好和代表性的 Windows 文件名。
// 输出：无界面的 Node 断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { constrain, FIT, GRID_SIZE_KEY, gridSize, gridWheel, readGridSize, rowAnchor, wheelPixels, zoomAt, zoomKey } from '../src/lib/zoom.ts';
import { assetNameError, mayRenameOnClick, splitAssetName } from '../src/lib/assetRename.ts';

const viewport = { width: 600, height: 400 };
const assertNear = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} != ${b}`);

test('exponential zoom anchors the media coordinate at the cursor while unclamped', () => {
  const before = { x: 60, y: -50, scale: 2 };
  const cursor = { x: 120, y: 80 };
  const after = zoomAt(before, cursor, 146, viewport, viewport);
  assertNear(after.scale, 2 * Math.exp(146 * .002));
  assertNear((cursor.x - before.x) / before.scale, (cursor.x - after.x) / after.scale);
  assertNear((cursor.y - before.y) / before.scale, (cursor.y - after.y) / after.scale);
  assert.equal(zoomAt(FIT, cursor, 10000, viewport, viewport).scale, 16);
  assert.deepEqual(zoomAt(FIT, cursor, -10000, viewport, viewport), { x: 0, y: 0, scale: .1 });
});

test('pan clamps each axis independently and centers undersized media', () => {
  assert.deepEqual(constrain({ x: 900, y: -900, scale: 2 }, viewport, { width: 450, height: 150 }), { x: 150, y: 0, scale: 2 });
  assert.deepEqual(constrain({ x: -900, y: 900, scale: 3 }, viewport, { width: 400, height: 200 }), { x: -300, y: 100, scale: 3 });
});

test('grid has fine wheel steps, bounded storage, anchor math and keypad shortcuts', () => {
  assertNear(gridWheel(gridWheel(200, 13), -13), 200);
  assert.ok(gridWheel(200, 1) > 200 && gridWheel(200, 1) < 201);
  assert.equal(gridWheel(200, -10000), 120);
  assert.equal(gridWheel(200, 10000), 360);
  assert.equal(gridSize(202.8), 203);
  assert.equal(readGridSize({ getItem: (key) => key === GRID_SIZE_KEY ? '237' : null }), 237);
  assert.equal(readGridSize({ getItem: () => 'oops' }), 200);
  assert.equal(readGridSize({ getItem: () => { throw new Error('disabled'); } }), 200);
  assert.equal(wheelPixels(-3, 1, 480), -48);
  assert.equal(wheelPixels(1, 2, 480), 480);
  assert.deepEqual(rowAnchor(460, 50, 170, 4, 30), { index: 8, inset: 70 });
  assert.equal(rowAnchor(49, 50, 170, 4, 30), null);
  for (const [key, code, action] of [['=', 'Equal', 'in'], ['+', 'NumpadAdd', 'in'], ['_', 'Minus', 'out'], ['-', 'NumpadSubtract', 'out'], ['Insert', 'Numpad0', 'reset'], ['0', 'Digit0', 'reset'], ['x', 'KeyX', null]]) assert.equal(zoomKey(key, code), action);
});

test('rename selects the final suffix only and rejects unsafe main names', () => {
  assert.deepEqual(splitAssetName('a.b.MP4'), { stem: 'a.b', extension: '.MP4' });
  assert.deepEqual(splitAssetName('.gitignore'), { stem: '.gitignore', extension: '' });
  assert.deepEqual(splitAssetName('image'), { stem: 'image', extension: '' });
  for (const stem of ['', ' ', 'x/y', 'x\\y', 'a?', 'NUL', 'CON .x', 'LPT³', 'a:', 'a.', 'a ', 'x\n', '😀'.repeat(130)]) assert.ok(assetNameError(stem, '.mp4'), stem);
  assert.ok(assetNameError('new.mp4', ''));
  assert.ok(assetNameError('.clipex_trash', ''));
  assert.equal(assetNameError('片段.v2', '.MP4'), null);
  assert.equal(assetNameError('.gitignore', ''), null);
  assert.equal(mayRenameOnClick(1, 500), false);
  assert.equal(mayRenameOnClick(2, 501), false);
  assert.equal(mayRenameOnClick(1, 501), true);
});
