// 职责：验收同哈希隔离 Release 的更新设置与联网禁用边界。
// 输入：隔离主窗口 CDP、临时数据根和受权限约束的 IPC。
// 输出：设置持久化、启动计时窗、双入口检查与浏览器打开拦截证据。
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const tab = '#settings-tab-update';
const panel = '#settings-panel-update';
const badge = '[data-update-badge]';
const auto = `${panel} [data-update-auto]`;
const prerelease = `${panel} [data-update-prerelease]`;
const check = `${panel} [data-update-check]`;

async function openUpdateSettings(page) {
  await page.click('[data-testid="open-settings"]');
  await page.click(tab);
  await page.wait('update settings are loaded', (sel) => document.querySelector(sel)?.getClientRects().length > 0, check);
}

async function expectSwitch(page, selector, checked) {
  await page.wait('update setting shows persisted value', (sel, value) => {
    const field = document.querySelector(sel);
    return field && !field.disabled && (field.checked ?? (field.getAttribute('aria-checked') === 'true')) === value;
  }, selector, checked);
}

export async function exerciseUpdate(page, root, invoke) {
  let proxyConnections = 0;
  const proxy = createServer((socket) => { proxyConnections++; socket.destroy(); });
  await new Promise((resolve, reject) => {
    proxy.once('error', reject);
    proxy.listen(0, '127.0.0.1', resolve);
  });
  try {
    await page.wait('Tauri initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
    const { thumbs_root_dir: thumbs } = await invoke('runtime_paths');
    assert.equal(thumbs.toLowerCase(), join(root, 'data', 'thumbs').toLowerCase());
    assert.deepEqual(await invoke('list_roots'), []);
    const settings = await invoke('get_settings');
    const manualUrl = `http://127.0.0.1:${proxy.address().port}`;
    const saved = await invoke('update_settings', { settings: { ...settings, close_to_tray: false,
      network_proxy: { mode: 'manual', manual_url: manualUrl } } });
    assert.equal(saved.network_proxy?.manual_url, manualUrl);
    const result = await exerciseSettings(page, root, invoke);
    assert.equal(proxyConnections, 0, 'Unexpected update connection to the isolated proxy');
    return { ...result, proxyConnections };
  } finally {
    await new Promise((resolve, reject) => proxy.close((error) => error ? reject(error) : resolve()));
  }
}

async function exerciseSettings(page, root, invoke) {
  const config = async () => JSON.parse(await readFile(join(root, 'data', 'config.json'), 'utf8'));
  const view = await invoke('get_update_settings');
  assert.equal(view.checks_available, false);
  assert.equal(view.auto_check_updates, true);
  assert.equal(view.include_prerelease_updates, true);
  assert.equal(view.last_update_check_ts, null);
  assert.match(view.current_version, /^\d+\.\d+\.\d+/);
  await openUpdateSettings(page);
  await page.wait('current version and empty last-check date', (sel, version) => {
    const text = document.querySelector(sel)?.textContent ?? '';
    return text.includes(version) && text.includes('尚未检查');
  }, panel, view.current_version);
  assert(await page.eval((sel) => document.querySelector(sel)?.disabled, check));
  const automatic = await invoke('check_for_updates', { manual: false });
  assert.equal(automatic.status, 'skipped');
  const manual = await invoke('check_for_updates', { manual: true });
  assert.equal(manual.status, 'failed');
  assert(manual.message?.trim());
  for (const url of [
    'https://github.com/Old-Paper/ClipEX/releases/tag/v0.1.0',
    'https://github.com/another/ClipEX/releases/tag/v0.1.0',
  ]) {
    await assert.rejects(async () => invoke('open_update_release_url', { url }));
  }
  // Exercise the complete startup timer window before turning the switch off.
  await delay(6300);
  assert(!await page.eval((sel) => !!document.querySelector(sel), badge));
  assert.equal((await config()).last_update_check_ts, null);

  await expectSwitch(page, auto, true);
  await page.click(auto);
  await expectSwitch(page, auto, false);
  await expectSwitch(page, prerelease, true);
  await page.click(prerelease);
  await expectSwitch(page, prerelease, false);
  const ignored = await invoke('ignore_update_version', { version: '9.9.9' });
  assert.equal(ignored.ignored_update_version, '9.9.9');
  await page.click('dialog[open] [aria-label="关闭设置"]');
  await page.wait('settings dialog closed', () => !document.getElementById('settings-tab-update'));
  assert.equal((await config()).ignored_update_version, '9.9.9');
  assert.equal((await invoke('get_update_settings')).ignored_update_version, '9.9.9');
  const cleared = await invoke('clear_ignored_update_version');
  assert.equal(cleared.ignored_update_version, null);
  assert.equal((await invoke('get_update_settings')).ignored_update_version, null);
  const saved = await config();
  assert.equal(saved.auto_check_updates, false);
  assert.equal(saved.include_prerelease_updates, false);
  assert.equal(saved.ignored_update_version, null);
  assert.equal(saved.last_update_check_ts, null);
  return { scenario: 'update', isolatedAutomatic: automatic.status, isolatedManual: manual.status,
    isolatedBrowserBlocked: true, badgeAbsent: true, lastCheckUnchanged: true, persistedTogglesAndIgnore: true };
}
