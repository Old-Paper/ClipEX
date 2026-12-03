// 职责：用隔离主窗口的公开界面挂载素材库、选择保存目录和导航。
// 输入：宿主 CDP、已验证的一次性根与 Job PID；外部页面只观察。
// 输出：当前库 ID、选中的 Saved 目录、真实抽屉和设置遮挡证据。
import assert from 'node:assert/strict';
import { join, normalize } from 'node:path';
import { until } from './smoke-step12d-cdp.mjs';


export const invoke = (p, cmd, args = {}) => p.eval((name, payload) => window.__TAURI_INTERNALS__.invoke(name, payload), cmd, args);
const has = (p, sel) => p.wait(`visible ${sel}`, (s) => !!document.querySelector(s)?.getClientRects().length, sel);

export async function seedLibrary(host, context) {
  const { root } = context;
  const { thumbs_root_dir } = await invoke(host, 'runtime_paths');
  assert.equal(normalize(thumbs_root_dir).toLowerCase(), normalize(join(root, 'data', 'thumbs')).toLowerCase());
  assert.deepEqual(await invoke(host, 'list_roots'), []);
  // Let the Job controller close normally even when an assertion aborts midway.
  const settings = await invoke(host, 'get_settings');
  assert.equal((await invoke(host, 'update_settings', { settings: { ...settings, close_to_tray: false } })).close_to_tray, false);
  // Seed only the empty mount, like STEP 13-C; selection of the actual filing target is a UI action.
  const { root_id: rootId } = await invoke(host, 'add_root', { path: join(root, 'FixtureLibrary') });
  const scan = await invoke(host, 'scan_root', { rootId, forceRehash: false });
  assert(scan.complete && scan.indexed === 0);
  return { rootId };
}

export async function chooseFolder(host, rootId) {
  const tab = `[data-workspace-root="${rootId}"]`;
  await has(host, tab);
  await host.click(tab);
  const saved = `[data-drop-root-id="${rootId}"][data-folder-path="Saved"] [data-folder-select]`;
  await until('Saved row or collapsed fixture root', () => host.eval((s) => document.querySelector(s) || document.querySelector('[data-folder-path=""] [aria-expanded=false]') ? true : false, saved));
  if (!await host.eval((s) => !!document.querySelector(s), saved)) await host.click('[data-folder-path=""] [aria-expanded=false]');
  await host.click(saved);
  await has(host, `${saved}[aria-current=true]`);
  await host.click('[data-browser-enter]');
  await has(host, '[data-portal-start-page]');
  return rootId;
}

export async function navigate(host, id, url) {
  const button = `[data-portal-catalog-site="${id}"]`;
  assert.equal(await host.eval(s => document.querySelector(s)?.title, button), url);
  await host.click(button);
  await host.wait(`navigated to ${id}`, (expected) => document.querySelector('[data-portal-url]')?.value === expected, url);
}

export async function panels(host, observer, verifyTarget = true) {
  const width = async () => (await observer.send('Page.getLayoutMetrics')).cssLayoutViewport.clientWidth;
  const full = await width();
  await host.click('[data-portal-sniffer-open]');
  await has(host, '[data-portal-drawer-slot][aria-hidden=false] [data-portal-sniffer-drawer]');
  const reduced = await until('child shrank to acknowledged drawer slot', async () => {
    const actual = await width();
    const css = await host.eval(() => document.querySelector('[data-portal-native-viewport]').getBoundingClientRect().width);
    return actual < full - 80 && Math.abs(actual - css) <= 2 && actual;
  });
  if (verifyTarget) await host.wait('confirmed sniffer destination is Saved', () => document.querySelector('[data-portal-sniffer-drawer]')?.innerText.includes('Saved'));
  await host.click('[aria-label="关闭嗅探抽屉"]');
  await until('child restored after drawer', async () => Math.abs(await width() - full) <= 2);
  await host.click('[data-portal-settings]');
  await has(host, 'dialog[data-portal-browser-settings]:modal');
  await host.click('[aria-label="关闭浏览器设置"]');
  await host.wait('settings dismissed', () => !document.querySelector('[data-portal-browser-settings]'));
  console.log(`drawer_child_width=${full}->${reduced}->${full} modal_after_native_ack=true`);
}
