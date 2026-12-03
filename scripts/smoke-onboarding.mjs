// 职责：在隔离主窗中验证引导抑制、重开、无覆盖建库及首轮扫描。
// 输入：已有冒烟 Job 的 CDP 页面、独立临时根目录和测试 IPC 调用器。
// 输出：持久化设置、挂载及扫描的断言结果；从不接触真实素材。
import assert from 'node:assert/strict';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const dialog = 'dialog[data-onboarding][open]';
const step = (n) => `${dialog}[data-onboarding-step="${n}"]`;
const control = (name) => `${dialog} [data-onboarding-${name}]`;
const visible = (page, selector) => page.wait(`visible: ${selector}`, (sel) =>
  !!document.querySelector(sel)?.getClientRects().length, selector);
const absent = (page, selector) => page.wait(`closed: ${selector}`, (sel) =>
  !document.querySelector(sel), selector);

async function reopen(page) {
  await page.click('[data-testid="open-settings"]');
  await visible(page, 'dialog[open] [data-onboarding-reopen]');
  await page.click('dialog[open] [data-onboarding-reopen]');
  try {
    await visible(page, step(1));
  } catch (error) {
    const dialogs = await page.eval(() => Array.from(document.querySelectorAll('dialog'), (el) =>
      ({ open: el.open, onboarding: el.dataset.onboardingStep, title: el.getAttribute('aria-labelledby') })));
    throw new Error(`Reopen did not show step 1: ${JSON.stringify(dialogs)}`, { cause: error });
  }
  assert.equal(await page.eval((sel) => document.querySelector(sel)?.checked,
    `${dialog} [data-onboarding-choice="existing"]`), true);
}

export async function exerciseOnboarding(page, root, invoke) {
  await page.wait('Tauri initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');
  const { thumbs_root_dir: thumbs } = await invoke('runtime_paths');
  assert.equal(thumbs.toLowerCase(), join(root, 'data', 'thumbs').toLowerCase());
  const parent = join(root, 'onboarding-fixtures');
  const original = join(parent, 'existing.txt');
  await mkdir(parent);
  await writeFile(original, 'unchanged');
  assert.deepEqual(await invoke('onboarding_status'), { onboarding_suppressed: true });
  assert.deepEqual(await invoke('list_roots'), []);
  assert.equal((await invoke('get_settings')).onboarding_completed, false);
  await visible(page, '[data-testid="open-settings"]');
  await absent(page, dialog);

  await reopen(page);
  await page.click(control('skip'));
  await absent(page, dialog);
  assert.equal((await invoke('get_settings')).onboarding_completed, true);
  assert.deepEqual(await invoke('list_roots'), []);

  await reopen(page);
  await page.click(`${dialog} [data-onboarding-choice="new"]`);
  await page.click(control('next'));
  await visible(page, step(2));
  await page.write(control('path'), parent);
  await page.write(control('name'), 'existing.txt');
  await page.click(control('next'));
  await page.wait('existing filename rejected', (sel) =>
    document.querySelector(sel)?.textContent.includes('同名'), step(2));
  assert.equal(await readFile(original, 'utf8'), 'unchanged');
  assert.deepEqual(await invoke('list_roots'), []);

  await page.write(control('name'), 'ClipEX_Assets');
  await page.click(control('next'));
  await visible(page, step(3));
  for (const preference of ['close-to-tray', 'ignore-sidecar-files']) {
    assert.equal(await page.eval((sel) => document.querySelector(sel)?.checked, control(preference)), true);
    await page.click(control(preference));
  }
  await page.click(control('finish'));
  await absent(page, dialog);
  const settings = await invoke('get_settings');
  assert.equal(settings.onboarding_completed, true);
  assert.equal(settings.close_to_tray, false);
  assert.equal(settings.ignore_sidecar_files, false);
  const mounted = await invoke('list_roots');
  assert.equal(mounted.length, 1);
  assert.equal(mounted[0].display_path, join(parent, 'ClipEX_Assets'));
  assert.deepEqual(await readdir(join(parent, 'ClipEX_Assets')), []);
  await page.wait('first scan completed in normal library toolbar', () =>
    document.querySelector('[data-testid="scan-summary"]')?.textContent.includes('扫描完成'));

  await reopen(page);
  await page.click(control('skip'));
  await absent(page, dialog);
  assert.deepEqual((await invoke('list_roots')).map(({ root_id }) => root_id), mounted.map(({ root_id }) => root_id));
  assert.equal(await readFile(original, 'utf8'), 'unchanged');
  assert.equal((await invoke('get_settings')).ignore_sidecar_files, false);

  await reopen(page);
  await page.click(`${dialog} [data-onboarding-choice="rclone"]`);
  await page.click(control('sync'));
  await absent(page, dialog);
  await visible(page, 'dialog[open] #settings-tab-sync[aria-selected="true"]');
  assert.deepEqual(await invoke('list_roots'), mounted);
  return { scenario: 'onboarding', autoSuppressed: true, manualReopen: true,
    skipPersisted: true, existingFilePreserved: true, createdAndMounted: 1,
    preferencesPersisted: true, firstScanCompleted: true, rcloneSettingsOpened: true };
}
