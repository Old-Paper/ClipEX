// 职责：验证素材浏览偏好及筛选的独立规则。
// 输入：内存存储、模拟控件值和时长草稿。
// 输出：默认值、落盘、重置、计数、单位和查询序列化断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { makeLocalSearchRequest, makeSemanticSearchRequest, semanticSort } from '../src/ai/searchRules.mjs';
import { BROWSE_PREFERENCES_KEY, DEFAULT_BROWSE_PREFERENCES, SORT_LABELS,
  readBrowsePreferences, writeBrowsePreferences } from '../src/lib/browsePreferences.ts';
import { BROWSE_FILTER_DEBOUNCE_MS, changeDurationUnit, countBrowseFilters, defaultBrowseFilters,
  durationToSeconds, serializeBrowseFilters, toggleChoice } from '../src/lib/browseFilters.ts';

function memoryStorage() {
  const state = new Map();
  return { getItem: (key) => state.get(key) ?? null, setItem: (key, value) => state.set(key, value) };
}

test('sorting defaults to newest import and all nine fields are available', () => {
  assert.deepEqual(readBrowsePreferences().sort, { field: 'imported_at', dir: 'desc' });
  assert.equal(Object.keys(SORT_LABELS).length, 9);
  const storage = memoryStorage();
  storage.setItem(BROWSE_PREFERENCES_KEY, '{broken');
  assert.deepEqual(readBrowsePreferences(storage), DEFAULT_BROWSE_PREFERENCES);
  storage.setItem(BROWSE_PREFERENCES_KEY, JSON.stringify({ sort: { field: 'toString', dir: 'up' }, layout: 'adaptive' }));
  assert.deepEqual(readBrowsePreferences(storage), DEFAULT_BROWSE_PREFERENCES);
});

test('sort, list and three visibility switches survive a fresh read', () => {
  const storage = memoryStorage();
  const state = { sort: { field: 'name', dir: 'asc' }, sortExplicit: true, layout: 'list',
    card: { name: false, kind: true, secondary: false } };
  writeBrowsePreferences(storage, state);
  assert.deepEqual(readBrowsePreferences(storage), state);
  assert.doesNotThrow(() => writeBrowsePreferences({ setItem() { throw Error(); } }, state));
});

test('clip filters bind exact values and count choices, including zero stars', () => {
  const filters = { ...defaultBrowseFilters(), kinds: ['video', 'audio'], rights: ['unfilled', 'missing_certificate'],
    copyright: [null, 'copyrighted', 'copyright_free'],
    ratings: [5, 0], duration: { min: '0', max: '1.5', unit: 'minutes' }, imported: 'last7d',
    untagged: true, hasNote: true };
  assert.equal(BROWSE_FILTER_DEBOUNCE_MS, 150);
  assert.equal(countBrowseFilters(filters), 13);
  assert.deepEqual(serializeBrowseFilters(filters), {
    media_kinds: ['audio', 'video'], rights_badges: ['missing_certificate', 'unfilled'], ratings: [0, 5],
    copyright_statuses: ['copyright_free', 'copyrighted', null],
    duration_min_secs: 0, duration_max_secs: 90, imported_within: 'last7d', untagged: true, has_note: true,
  });
  assert.deepEqual(toggleChoice(toggleChoice([0], 5, true), 0, false), [5]);
});

test('unmarked is a selected value, not the absence of a copyright filter', () => {
  const filters = defaultBrowseFilters();
  assert.equal(serializeBrowseFilters(filters).copyright_statuses, null);
  filters.copyright = toggleChoice(filters.copyright, null, true);
  assert.deepEqual(serializeBrowseFilters(filters).copyright_statuses, [null]);
  assert.equal(countBrowseFilters(filters), 1);
  assert.deepEqual(toggleChoice(filters.copyright, null, false), []);
});

test('copyright status and authorization filters reach local and explicit semantic AI requests', () => {
  const filters = { ...defaultBrowseFilters(), copyright: ['unknown_pending', null], rights: ['pixabay_certified'] };
  const query = { ...serializeBrowseFilters(filters), root_id: 'lib', media_type: null, offset: 0, limit: 32 };
  const local = makeLocalSearchRequest(query, 'BGM', null, null);
  const semantic = makeSemanticSearchRequest(semanticSort(query, false), 'BGM', null);
  for (const request of [local, semantic]) {
    assert.deepEqual(request.query.copyright_statuses, [null, 'unknown_pending']);
    assert.deepEqual(request.query.rights_badges, ['pixabay_certified']);
  }
});

test('filter reset clears all fields independently of persisted sorting', () => {
  const storage = memoryStorage();
  const prefs = { ...DEFAULT_BROWSE_PREFERENCES, sort: { field: 'duration', dir: 'asc' } };
  writeBrowsePreferences(storage, prefs);
  const edited = defaultBrowseFilters();
  edited.kinds.push('video');
  edited.copyright.push('copyright_free');
  edited.duration.max = '40';
  const reset = defaultBrowseFilters();
  assert.equal(countBrowseFilters(reset), 0);
  assert.ok(Object.values(serializeBrowseFilters(reset)).every((value) => value === null));
  assert.deepEqual(readBrowsePreferences(storage), prefs);
});

test('duration unit switches preserve physical bounds and reject inverted or invalid values', () => {
  const value = { min: '1.234', max: '90', unit: 'seconds' };
  const minutes = changeDurationUnit(value, 'minutes');
  assert.equal(minutes.max, '1.5');
  assert.deepEqual(changeDurationUnit(minutes, 'seconds'), value);
  assert.equal(durationToSeconds('0', 'minutes'), 0);
  for (const raw of ['', '-1', 'Infinity', '1e100']) assert.equal(durationToSeconds(raw, 'seconds'), null);
  const invalid = { ...defaultBrowseFilters(), duration: { ...value, min: '91' } };
  assert.equal(serializeBrowseFilters(invalid).duration_max_secs, null);
  assert.equal(countBrowseFilters(invalid), 0);
});

test('semantic matches default to relevance unless the user selected a sort', () => {
  const query = { sort_field: 'imported_at', sort_dir: 'desc', root_id: 'lib', offset: 12 };
  assert.deepEqual(semanticSort(query, false), { ...query, sort_field: null, sort_dir: null });
  assert.equal(semanticSort(query, true), query);
});
