// 职责：在隔离实例中验证回收站确认走应用内模态而非被 ACL 拒绝的原生 confirm。
// 输入：Release 可执行文件、系统临时目录下的新测试根与回环 CDP 端口。
// 输出：右键菜单确认与取消两条路径的断言结果；从不接触真实素材库。
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { randomUUID } from 'node:crypto';
import { setTimeout as delay } from 'node:timers/promises';
import { pageSession, until } from './smoke-step12d-cdp.mjs';

const exe = process.argv[2];
assert(exe, 'usage: node scripts/smoke-trash-confirm.mjs <ClipEX.exe>');

const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64');

async function freePort() {
  const server = createServer();
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  const { port } = server.address();
  await new Promise((resolve, reject) => server.close((error) => (error ? reject(error) : resolve())));
  return port;
}

async function fixture(parent) {
  const library = join(parent, 'library');
  await mkdir(library);
  for (const name of ['trash-a.png', 'trash-b.png']) await writeFile(join(library, name), PNG);
  return library;
}

const root = join(tmpdir(), `clipex-step11a-${randomUUID()}`);
await mkdir(root);
const port = await freePort();
let child;
try {
  const library = await fixture(root);
  const env = { ...process.env,
    CLIPEX_MEDIA_SMOKE_ROOT: root,
    CLIPEX_MCP_SMOKE: '1',
    CLIPEX_HOST_SMOKE_CDP: String(port),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
  };
  for (const key of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY']) env[key] = 'http://127.0.0.1:1';
  env.NO_PROXY = '127.0.0.1,tauri.localhost,asset.localhost,ipc.localhost';
  child = spawn(exe, ['--isolated-media-smoke'], { env, windowsHide: true, stdio: 'ignore' });

  const page = await pageSession(port, (target) => /^https?:\/\/tauri\.localhost(?:\/|$)/.test(target.url), 'trash confirm');
  await page.wait('ClipEX host title', () => document.title === 'ClipEX');
  await page.wait('Tauri initialized', () => typeof window.__TAURI_INTERNALS__?.invoke === 'function');

  const mounted = await page.eval(async (path) => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const { root_id: rootId } = await invoke('add_root', { path });
    await invoke('scan_root', { rootId, forceRehash: false });
    return rootId;
  }, library);
  await page.send('Page.reload');
  await delay(600);
  await page.wait('library card present', () => !!document.querySelector('[data-asset-id]'));
  assert.equal(await page.eval(() => typeof window.confirm), 'function',
    'The dialog plugin still overrides window.confirm; the override is expected to be present.');
  assert.equal(await page.eval(async () => {
    // Prove the previous failure mode: the override rejects under the current ACL.
    try { await window.confirm('probe'); return 'resolved'; } catch { return 'rejected'; }
  }), 'rejected', 'window.confirm no longer rejects; this app must not rely on it either way');

  const openMenu = (index) => page.eval((i) => {
    const card = document.querySelectorAll('[data-asset-id]')[i];
    if (!card) return false;
    card.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true,
      clientX: 40, clientY: 40, button: 2 }));
    return true;
  }, index);
  const waitMenu = () => until('asset context menu', () => page.eval(() =>
    !!document.querySelector('[data-folder-popup] [role="menuitem"]')));
  const clickTrashItem = () => page.eval(() => {
    const item = [...document.querySelectorAll('[data-folder-popup] button')]
      .find((button) => button.textContent.includes('移入回收站'));
    if (!item) return false;
    item.click();
    return true;
  });
  const dialogOpen = () => page.eval(() => !!document.querySelector('dialog[data-testid="trash-move-confirm"][open]'));
  const clickDialog = (testid) => page.eval((id) => {
    const dialog = document.querySelector('dialog[data-testid="trash-move-confirm"][open]');
    if (!dialog) return false;
    const button = id === 'cancel'
      ? [...dialog.querySelectorAll('button')].find((node) => node.textContent === '取消')
      : dialog.querySelector(`[data-testid="${id}"]`);
    if (!button) return false;
    button.click();
    return true;
  }, testid);
  const trashCount = () => page.eval(async () => (await window.__TAURI_INTERNALS__.invoke('list_trash', {})).length);

  assert.equal(await openMenu(0), true, 'no asset card to right-click');
  await waitMenu();
  assert.equal(await clickTrashItem(), true, 'context menu has no trash item');
  await until('in-app trash confirmation', dialogOpen);
  assert.equal(await trashCount(), 0, 'cancelling must not move anything yet');
  assert.equal(await clickDialog('cancel'), true, 'dialog has no cancel button');
  await until('dialog closed after cancel', async () => !(await dialogOpen()));
  await delay(400);
  assert.equal(await trashCount(), 0, 'a cancelled confirmation must not trash the asset');

  assert.equal(await openMenu(0), true);
  await waitMenu();
  assert.equal(await clickTrashItem(), true);
  await until('in-app trash confirmation (approve)', dialogOpen);
  assert.equal(await clickDialog('trash-move-confirm-action'), true, 'dialog has no confirm button');
  await until('asset moved to trash', async () => (await trashCount()) === 1, 15000);

  // Delete 键与右键共用一个确认实现，这里单独覆盖键盘路径。
  await page.eval(() => {
    const card = document.querySelector('[data-asset-id]');
    card?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 }));
    card?.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 0 }));
    card?.dispatchEvent(new MouseEvent('click', { bubbles: true, button: 0 }));
  });
  await until('card selected', () => page.eval(() =>
    !!document.querySelector('[data-asset-id][data-selected]')));
  const pressDelete = async () => {
    for (const type of ['rawKeyDown', 'keyUp']) {
      await page.send('Input.dispatchKeyEvent', {
        type, key: 'Delete', code: 'Delete', windowsVirtualKeyCode: 46, nativeVirtualKeyCode: 46,
      });
    }
  };
  await pressDelete();
  await until('delete key opens in-app confirmation', dialogOpen);
  assert.equal(await trashCount(), 1, 'pressing Delete must not trash before confirmation');
  assert.equal(await clickDialog('trash-move-confirm-action'), true);
  await until('delete key trashed the asset', async () => (await trashCount()) === 2, 15000);

  console.log(JSON.stringify({ scenario: 'trash-confirm', root: mounted, cancelKept: true, approveTrashed: 1, deleteKeyTrashed: 2 }));
} finally {
  child?.kill();
  await delay(1500);
  await rm(root, { recursive: true, force: true }).catch(() => {});
}
