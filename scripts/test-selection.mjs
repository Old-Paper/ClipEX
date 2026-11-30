// 职责：回归 Win11 选择与虚拟网格框选纯逻辑。
// 输入：有序模拟素材、修饰键、内容几何及分页响应。
// 输出：Node 断言涵盖组合、边界、全量与过期分页。
import assert from 'node:assert/strict';
import test from 'node:test';
import { EMPTY_SELECTION, singleSelection, clickSelection, marqueeSelection, collectSelectionIds } from '../src/lib/selection.ts';
import { contentPoint, rectangle, gridBounds, gridContains, gridHits, scrollSpeed } from '../src/lib/selectionGeometry.ts';

const keys = (ctrlKey = false, shiftKey = false) => ({ ctrlKey, shiftKey });
const selected = (state) => [...state.ids];

test('Win11 clicks replace, toggle and preserve an anchor even on deselect', () => {
  let state = clickSelection(EMPTY_SELECTION, 'a', keys(), null);
  assert.deepEqual(selected(state), ['a']);
  state = clickSelection(state, 'b', keys(true), null);
  assert.deepEqual(selected(state), ['a', 'b']);
  state = clickSelection(state, 'b', keys(true), null);
  assert.deepEqual(selected(state), ['a']);
  assert.equal(state.anchor, 'b');
  state = clickSelection(state, 'd', keys(false, true), ['b', 'c', 'd']);
  assert.deepEqual(selected(state), ['b', 'c', 'd']);
  assert.equal(state.anchor, 'b');
  state = clickSelection(state, 'a', keys(true, true), ['a', 'b']);
  assert.deepEqual(selected(state), ['b', 'c', 'd', 'a']);
  assert.deepEqual(clickSelection(EMPTY_SELECTION, 'a', keys(false, true), null), singleSelection('a'));
});

test('marquee replaces, XORs or adds and leaves the Esc rollback snapshot untouched', () => {
  const base = singleSelection('a');
  const hits = new Set(['a', 'b']);
  assert.deepEqual(selected(marqueeSelection(base, new Set(['b']), keys())), ['b']);
  assert.deepEqual(selected(marqueeSelection(base, hits, keys(true))), ['b']);
  assert.deepEqual(selected(marqueeSelection(base, hits, keys(false, true))), ['a', 'b']);
  assert.deepEqual(selected(marqueeSelection(base, hits, keys(true, true))), ['a', 'b']);
  assert.deepEqual(marqueeSelection(base, new Set(), keys()), EMPTY_SELECTION);
  assert.deepEqual(base, singleSelection('a'));
});

test('fixed lane geometry covers reversed cross-row drags, clipping and gaps', () => {
  const g = { left: 14, top: 64, lanes: 3, width: 20, height: 10, gap: 5 };
  const bounds = gridBounds(rectangle({ x: 59, y: 97 }, { x: 40, y: 68 }), g);
  assert.deepEqual([...gridHits(bounds, 3, 8)], [1, 4, 7]);
  assert.equal(gridContains(bounds, 4, 3), true);
  assert.equal(gridContains(bounds, 2, 3), false);
  assert.deepEqual([...gridHits(bounds, 3, 0)], []);
  assert.deepEqual([...gridHits(gridBounds({ left: 35, top: 64, right: 38, bottom: 100 }, g), 3, 10)], []);
  assert.deepEqual([...gridHits(gridBounds({ left: 14, top: 75, right: 100, bottom: 78 }, g), 3, 10)], []);
});

test('content coordinates follow scroll offset; edge speed has center dead zone and cap', () => {
  const viewport = { x: 50, y: 100 };
  assert.deepEqual(contentPoint({ x: 57, y: 140 }, viewport, 0), { x: 7, y: 40 });
  assert.deepEqual(contentPoint({ x: 57, y: 140 }, viewport, 200), { x: 7, y: 240 });
  assert.equal(scrollSpeed(0, 400), -1200);
  assert.equal(scrollSpeed(32, 400), -600);
  assert.equal(scrollSpeed(200, 400), 0);
  assert.equal(scrollSpeed(368, 400), 600);
  assert.equal(scrollSpeed(900, 400), 1200);
  assert.equal(scrollSpeed(0, 0), 0);
});

test('select-all consumes every page in query order and stops after a stale response', async () => {
  const seen = [];
  const ids = ['q3', 'q1', 'q2', 'q4', 'q6'];
  const load = async (offset) => { seen.push(offset); return { ids: ids.slice(offset, offset + 2), total: ids.length }; };
  assert.deepEqual([...(await collectSelectionIds(load, () => true))], ids);
  assert.deepEqual(seen, [0, 2, 4]);
  let current = true;
  assert.equal(await collectSelectionIds(async () => { current = false; return { ids: ['old'], total: 1 }; }, () => current), null);
  assert.equal((await collectSelectionIds(async () => ({ ids: [], total: 0 }), () => true)).size, 0);
});

test('select-all rejects duplicates, shrinking totals and stalled offset before publishing', async () => {
  for (const tail of [{ ids: ['a'], total: 2 }, { ids: [], total: 1 }, { ids: [], total: 2 }]) {
    await assert.rejects(collectSelectionIds(async (offset) => offset ? tail : { ids: ['a'], total: 2 }, () => true), /请重试/);
  }
});
