// 职责：验证缩略图和波形故障提示按实际诊断分类。
// 输入：生产文案函数、缺失/超时/拒绝/不支持等合成状态。
// 输出：Node 测试，无需安装系统 FFmpeg 或加载用户素材库。
import assert from 'node:assert/strict';
import test from 'node:test';
import { derivedFaultReason, engineFailureReason, hasDerivedFault } from '../src/preview/mediaFaults.ts';

for (const [media_type, label] of [['video', '缩略图'], ['audio', '波形']]) {
  test(`${label}显示工具、缓存和编码故障，但不误报排队中素材`, () => {
    const card = { media_type, thumb_status: 'failed' };
    assert.equal(hasDerivedFault(card, false), true);
    assert.equal(hasDerivedFault({ ...card, thumb_status: 'pending' }, false), false);
    const health = { ffmpeg: { available: true }, ffprobe: { available: false, failure: 'permission_denied' } };
    assert.equal(derivedFaultReason(card, false, health), `${label}不可用：FFprobe执行被拒绝`);
    for (const [failure, cause] of [['missing', '缺失'], ['timed_out', '检测超时']]) {
      const sample = { ffmpeg: { available: false, failure } };
      assert.equal(derivedFaultReason(card, false, sample), `${label}不可用：FFmpeg${cause}`);
      assert.equal(engineFailureReason('预览', sample), `预览不可用：FFmpeg${cause}`);
    }
    assert.equal(derivedFaultReason(card, true, health), `${label}缓存读取失败`);
    assert.equal(derivedFaultReason({ ...card, thumb_status: 'unsupported' }, false, null), `${label}不可用：不支持此格式`);
    assert.match(derivedFaultReason(card, false, null), /解码失败/);
  });
}
