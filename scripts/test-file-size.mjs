// 职责：验证统一文件体积的进位、精度和空值处理。
// 输入：模拟素材索引、媒体探测和同步进度中的字节数。
// 输出：数值与 IPC 字符串使用相同英文单位，未知值与零值明确区分。
import assert from 'node:assert/strict';
import test from 'node:test';
import { formatFileSize } from '../src/lib/fileSize.ts';

test('file sizes use B, KB, MB and GB at binary thresholds', () => {
  for (const [bytes, expected] of [
    [0, '0 B'], [999, '999 B'], [1000, '1000 B'], [1023, '1023 B'], [1024, '1 KB'],
    [1_000_000, '976.56 KB'], [1024 ** 2, '1 MB'],
    [1_000_000_000, '953.67 MB'], [1024 ** 3, '1 GB'], [1024 ** 4, '1024 GB'],
  ]) {
    assert.equal(formatFileSize(bytes), expected);
    assert.equal(formatFileSize(String(bytes)), expected);
  }
});

test('file sizes retain useful fractions and omit trailing zeroes', () => {
  assert.equal(formatFileSize('1536'), '1.5 KB');
  assert.equal(formatFileSize(1280), '1.25 KB');
  assert.equal(formatFileSize(123_456_789), '117.74 MB');
  assert.equal(formatFileSize('18446744073709551615'), '17179869184 GB');
});

test('missing or invalid file sizes are not shown as zero bytes', () => {
  for (const value of [null, undefined, '', ' ', '1e3', '0x10', '1.5', ' 1024', '-1', -1, 1.5, NaN, Infinity]) {
    assert.equal(formatFileSize(value), '');
  }
  assert.equal(formatFileSize('0'), '0 B');
});
