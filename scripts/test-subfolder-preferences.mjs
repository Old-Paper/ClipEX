// 职责：验证递归及目录分区的持久化规则。
// 输入：内存存储、旧数据和存储异常。
// 输出：默认开启、独立落盘与失败回退断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { INCLUDE_SUBFOLDERS_KEY, SUBFOLDERS_EXPANDED_KEY,
  readSubfolderPreference, writeSubfolderPreference } from '../src/lib/subfolderPreferences.ts';

const memoryStorage = () => {
  const values = new Map();
  return { getItem: (key) => values.get(key) ?? null, setItem: (key, value) => values.set(key, value) };
};

test('recursion and covers default to open and are persisted independently', () => {
  const storage = memoryStorage();
  assert.equal(readSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, storage), true);
  assert.equal(readSubfolderPreference(SUBFOLDERS_EXPANDED_KEY, storage), true);
  writeSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, false, storage);
  assert.equal(readSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, storage), false);
  assert.equal(readSubfolderPreference(SUBFOLDERS_EXPANDED_KEY, storage), true);
  writeSubfolderPreference(SUBFOLDERS_EXPANDED_KEY, false, storage);
  writeSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, true, storage);
  assert.equal(readSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, storage), true);
  assert.equal(readSubfolderPreference(SUBFOLDERS_EXPANDED_KEY, storage), false);
});

test('invalid or blocked storage does not disable recursion or covers', () => {
  const storage = memoryStorage();
  storage.setItem(INCLUDE_SUBFOLDERS_KEY, 'null');
  assert.equal(readSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, storage), true);
  const blocked = { getItem() { throw Error(); }, setItem() { throw Error(); } };
  assert.equal(readSubfolderPreference(SUBFOLDERS_EXPANDED_KEY, blocked), true);
  assert.doesNotThrow(() => writeSubfolderPreference(INCLUDE_SUBFOLDERS_KEY, false, blocked));
});
