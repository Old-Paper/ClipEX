// 职责：离线验证同步界面 404 诊断与固定文案安全边界。
// 输入：现行和旧版模拟预检错误及未知 IPC 错误文本。
// 输出：目标定位、恢复指引、脱敏及其他诊断未变的断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { bisyncReasonText, bisyncStateText, REMOTE_ROOT_MISSING, REMOTE_ROOT_TRASHED, syncErrorDetail, syncErrorText } from '../src/lib/syncText.ts';

const titles = [
  '无法访问云端备份目录（使用了已保存的目录绑定）。',
  '无法访问云端备份目录（本次按名称查找或创建）。',
];

test('Drive target 404 shows the binding source and safe next steps', () => {
  for (const title of titles) {
    const text = syncErrorText({ code: REMOTE_ROOT_MISSING, message: title });
    assert.ok(text.startsWith(`${title} Drive 返回 404：当前授权无法访问，或目录不存在。\n1. 检查回收站：`));
    assert.ok(text.includes('\n2. 检查应用权限：'));
    for (const step of ['按原备份名称查找', '回收站', '还原后重试', 'drive.file', '已向应用授权', '不要手动新建同名目录', '只有打算从头备份时']) {
      assert.ok(text.includes(step), step);
    }
    assert.ok(syncErrorDetail({ code: REMOTE_ROOT_MISSING, message: title }, 'prepare_remote').endsWith('[阶段: 准备远端目录 | 错误码: remote_root_missing]'));
  }
});

test('legacy or unknown 404 text receives generic safe guidance', () => {
  const fallback = syncErrorText({ code: REMOTE_ROOT_MISSING });
  assert.ok(fallback.startsWith('无法访问云端备份目录。'));
  for (const message of [
    '无法访问云端备份目录或其上级目录。',
    '无法访问云端备份目录（本次按名称定位）。',
    '无法访问云端备份目录的上级目录（使用了已保存的目录绑定）。',
    '无法访问云端备份目录的上级目录（本次按名称定位备份目录）。',
    `${titles[0]}fixture-private-body`,
  ]) {
    assert.equal(syncErrorText({ code: REMOTE_ROOT_MISSING, message }), fallback);
  }
});

test('trash guidance covers ancestor trash and other diagnostics stay fixed', () => {
  assert.match(syncErrorText({ code: REMOTE_ROOT_TRASHED }), /或其某个上级目录.*还原被移入回收站的目录/);
  assert.match(syncErrorText({ code: 'oauth_reauthorize', message: titles[0] }), /重新连接/);
  assert.match(syncErrorText({ code: 'drive_proxy_auth', message: titles[0] }), /407/);
  assert.match(syncErrorText({ code: 'drive_timeout', message: titles[0] }), /超时/);
});

test('bisync health distinguishes initialization, interrupted work and an unsafe workspace', () => {
  assert.deepEqual(Object.keys(bisyncStateText), ['ready', 'needs_init', 'needs_recovery']);
  assert.match(bisyncReasonText.not_initialized, /先核对两端/);
  assert.match(bisyncReasonText.listings_incomplete, /清单缺失或不完整.*常规双向同步已停用/);
  assert.match(bisyncReasonText.interrupted, /未完整结束.*常规双向同步已停用/);
  assert.match(bisyncReasonText.unsafe_workspace, /不能初始化或恢复/);
});

test('bisync and media errors use only fixed guidance, without echoing sensitive diagnostics', () => {
  const message = 'opaque-approval-token C:\\fixture-private';
  for (const [code, guidance] of [
    ['bisync_review_required', /不会自动运行 --resync/],
    ['needs_init', /尚未初始化.*再确认初始化/],
    ['needs_recovery', /清单或工作状态异常.*再决定是否恢复/],
    ['bisync_confirmation_stale', /确认已失效/],
    ['bisync_preparation_collision', /先备份并人工核对/],
    ['media_conflict_stale', /刷新媒体冲突/],
    ['media_conflict_target_exists', /不同文件，未覆盖/],
  ]) {
    const text = syncErrorDetail({ code, message }, 'bisync_media');
    assert.match(text, guidance);
    assert.ok(text.includes(`错误码: ${code}`));
    assert.ok(!text.includes(message));
  }
});
