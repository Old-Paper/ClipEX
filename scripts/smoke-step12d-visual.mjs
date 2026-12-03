// 职责：离线验证素材网真实桌面可见、鼠标可点、且不覆盖 Tauri 控件。
// 输入：由同哈希隔离冒烟验证归属的主窗和素材网 CDP，会话路径与进程 PID。
// 输出：前台窗口命中类、桌面色块和可信点击证据，含恢复和抽屉变形。
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { until } from './smoke-step12d-cdp.mjs';

const execute = promisify(execFile);
const probeScript = fileURLToPath(new URL('./smoke-step12d-visual.ps1', import.meta.url));
const viewport = '[data-portal-native-viewport]';
const portalTab = '[data-workspace-online="pixabay"]';
const archiveToggle = '[data-portal-open-drawer]';
const archiveDrawer = '[data-portal-drawer]';
const archiveClose = '[data-portal-close-drawer]';
const marker = '#visual-marker';
const library = '[data-workspace-root]';
const baseline = { marker: '#26DD74', surround: '#175B9D' };
const clicked = { marker: '#FCA528', surround: '#C33C91' };
const modalColor = '#B16C38';

function colorDistance(actual, expected) {
  return Math.max(...[1, 3, 5].map((offset) =>
    Math.abs(parseInt(actual.slice(offset, offset + 2), 16) - parseInt(expected.slice(offset, offset + 2), 16))));
}
const colorWithin = (actual, expected) => colorDistance(actual, expected) <= 8;

function position(rect, name, fx, fy) {
  return { name, x: Math.round((rect.x + rect.w * fx) * rect.dpr), y: Math.round((rect.y + rect.h * fy) * rect.dpr) };
}

function checkHit(sample, hit) {
  assert.equal(sample.Hit, hit, JSON.stringify(sample));
  assert.equal(sample.DirectHit, hit, JSON.stringify(sample));
}

async function box(host, selector, actionable = false) {
  return host.wait(`visible geometry for ${selector}`, (sel, click) => {
    const node = document.querySelector(sel);
    if (!node) return false;
    const { x, y, width: w, height: h } = node.getBoundingClientRect();
    if (!w || !h || x < 0 || y < 0 || x + w > innerWidth + 1 || y + h > innerHeight + 1) return false;
    if (click && (node.disabled || !node.contains(document.elementFromPoint(x + w / 2, y + h / 2)))) return false;
    return { x, y, w, h, dpr: devicePixelRatio, width: innerWidth, height: innerHeight };
  }, selector, actionable);
}

export async function runVisual({ host, portal, launcher, root, appPid, hostPid, portalPid, getPortal }) {
  const checks = [];
  const record = (stage, result) => {
    checks.push({ stage, ...result });
    const summarize = ({ Name, DirectChildClass, Rgb }) => `${Name}:${DirectChildClass}/${Rgb[0]}`;
    console.log(`visual_stage=${stage} ${result.Width}x${result.Height} ${result.Samples.map(summarize).join(' ')}`);
  };
  let hwnd = 0;
  const probe = async (action, points = []) => {
    const payload = Buffer.from(JSON.stringify({ app: appPid, hwnd, host: hostPid, portal: portalPid, action, points })).toString('base64');
    const { stdout } = await execute(launcher, ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
      '-File', probeScript, '-Probe', payload], { cwd: root, timeout: 9000, windowsHide: true });
    return JSON.parse(stdout.trim());
  };
  const initial = await until('isolated ClipEX becomes foreground; activate the temporary window if needed', async () => {
    const state = await probe('foreground');
    return state.Foreground && state.Width > 0 && state.Height > 0 ? state : false;
  }, 18000);
  hwnd = initial.Hwnd;

  // Compare against the same CSS colors sampled from the host HWND on this monitor.
  // Compositor RGB can be color-managed (e.g. Display P3), not literal CSS sRGB.
  const reference = await host.eval((sel, colors) => {
    const toolbar = document.querySelector(sel).closest('header');
    const { x, y, height } = toolbar.getBoundingClientRect();
    const row = document.createElement('div');
    row.id = 'clipex-smoke-reference';
    Object.assign(row.style, { position: 'fixed', zIndex: '9999', pointerEvents: 'none', display: 'flex',
      left: `${x + 5}px`, top: `${y + (height - 20) / 2}px` });
    document.body.append(row);
    for (const color of colors) {
      const chip = document.createElement('span');
      Object.assign(chip.style, { width: '20px', height: '20px', background: color });
      row.append(chip);
    }
    return Array.from(row.children, (chip, index) => {
      const { x, y } = chip.getBoundingClientRect();
      return { name: colors[index], x: Math.round((x + 10) * devicePixelRatio), y: Math.round((y + 10) * devicePixelRatio) };
    });
  }, archiveToggle, [...Object.values(baseline), ...Object.values(clicked), modalColor]);
  const palette = await until('distinct Tauri color references on the physical desktop', async () => {
    const { Samples } = await probe('sample', reference);
    for (const sample of Samples) {
      checkHit(sample, 'host');
      assert(sample.Rgb.every((rgb) => colorWithin(rgb, sample.Rgb[0])), JSON.stringify(sample));
    }
    for (const [index, sample] of Samples.entries()) {
      assert(Samples.slice(index + 1).every((other) => colorDistance(sample.Rgb[0], other.Rgb[0]) >= 40), JSON.stringify(Samples));
    }
    return Object.fromEntries(Samples.map(({ Name, Rgb }) => [Name, Rgb[0]]));
  });

  async function prove(stage, colors, extra = []) {
    const matches = (rect, result) => Math.abs(rect.width * rect.dpr - result.Width) <= 2
      && Math.abs(rect.height * rect.dpr - result.Height) <= 2;
    const { rect, points, observed } = await until(`desktop pixels and z-order: ${stage}`, async () => {
      const rect = await box(host, `${viewport}[data-portal-status="ready"]`);
      const anchor = await box(host, archiveToggle);
      if (stage === 'restored') {
        const native = await probe('state');
        assert(matches(rect, native), `restored CSS/client dimensions differ: ${JSON.stringify({ rect, native })}`);
      }
      const points = [position(rect, 'marker', 0.5, 0.5), position(rect, 'top-left', 0.30, 0.12),
        position(rect, 'top-right', 0.95, 0.12), position(rect, 'bottom-left', 0.05, 0.88),
        position(rect, 'bottom-right', 0.95, 0.88), position(anchor, 'toolbar', 0.5, 0.5), ...extra];
      const result = await probe('sample', points);
      assert(matches(rect, result), `CSS origin/physical size mismatch: ${JSON.stringify({ rect, result })}`);
      assert(result.Responsive, `isolated main HWND did not answer WM_NULL during ${stage}`);
      for (const sample of result.Samples) {
        const control = sample.Name === 'toolbar' || extra.some(({ name }) => name === sample.Name);
        checkHit(sample, control ? 'host' : 'portal');
        const expected = palette[sample.Name === 'marker' ? colors.marker : colors.surround];
        if (control) {
          assert(!sample.Rgb.some((rgb) => Object.values(palette).some((color) => colorWithin(rgb, color))),
            `portal pixels overlap Tauri control: ${JSON.stringify(sample)}`);
        } else {
          assert(sample.Rgb.every((rgb) => colorWithin(rgb, expected)), `expected ${expected}: ${JSON.stringify(sample)}`);
        }
      }
      return { rect, points, observed: result };
    }, 9000);
    record(stage, observed);
    return { rect, points, size: observed };
  }

  async function clickHost(selector) {
    const rect = await box(host, selector, true);
    const { Samples: [target], Responsive } = await probe('clickHost', [position(rect, selector, 0.5, 0.5)]);
    checkHit(target, 'host');
    assert(Responsive, `isolated main HWND did not answer WM_NULL just after clicking ${selector}`);
  }

  async function clickMarker(point, count) {
    const portalRect = await box(portal, marker);
    assert(portalRect.w > 50 && portalRect.h > 30, 'fixture marker smaller than expected');
    const { Samples: [target] } = await probe('clickPortal', [point]);
    checkHit(target, 'portal');
    const events = await portal.wait('trusted desktop click reached offline marker', (expected) => {
      const hits = window.fixtureClicks.filter(([id]) => id === 'visual-marker');
      return hits.length >= expected ? hits : false;
    }, count);
    assert.deepEqual(events, Array.from({ length: count }, () => ['visual-marker', true]));
  }

  // DOM is a geometry locator and click witness only; composed-screen colors and Win32 hits are independent.
  const first = await prove('foreground', baseline);
  await clickMarker(first.points[0], 1);
  const afterClick = await prove('trusted-click-repaint', clicked);
  const resized = await probe('resize');
  assert(resized.Width < afterClick.size.Width && resized.Height < afterClick.size.Height, 'Win32 resize did not shrink the client area');
  await host.wait('resize updated main CSS viewport', (w, h) => innerWidth < w && innerHeight < h,
    afterClick.rect.width, afterClick.rect.height);
  await prove('resized', clicked);

  await clickHost(archiveToggle);
  const drawer = await box(host, archiveDrawer);
  await prove('drawer-open', clicked, [position(drawer, 'drawer', 0.5, 0.6)]);
  await clickHost(archiveClose);
  await host.wait('archive drawer gone', (sel) => !document.querySelector(sel), archiveDrawer);
  const withoutDrawer = await prove('drawer-closed', clicked);
  const dialog = '#clipex-smoke-visual-dialog';
  await host.eval((id, color, center, dpr) => {
    const item = document.createElement('dialog');
    item.id = id.slice(1);
    item.setAttribute('aria-label', 'Offline modal proof');
    Object.assign(item.style, { position: 'fixed', inset: 'auto', margin: '0', padding: '0', border: '0',
      left: `${center.x / dpr - 90}px`, top: `${center.y / dpr - 70}px`, width: '180px', height: '140px', background: color });
    // Clicking in the colored surface proves the suspended portal did not receive the input.
    item.addEventListener('click', (event) => { if (event.isTrusted) item.close(); });
    item.addEventListener('close', () => item.remove(), { once: true });
    document.body.append(item);
    item.showModal();
  }, dialog, modalColor, withoutDrawer.points[0], withoutDrawer.rect.dpr);
  const overlay = await until('modal fully replaces foreground portal in its covered area', async () => {
    const result = await probe('sample', [withoutDrawer.points[0]]);
    const [sample] = result.Samples;
    checkHit(sample, 'host');
    assert(sample.Rgb.every((rgb) => colorWithin(rgb, palette[modalColor])), JSON.stringify(sample));
    return result;
  });
  record('modal-open', overlay);
  await clickHost(dialog);
  await host.wait('trusted desktop click closed modal', (sel) => !document.querySelector(sel), dialog);
  const beforeSwitch = await prove('modal-closed', clicked);
  await clickHost(library);
  await host.wait('local library visible and native viewport absent', (sel) => !document.querySelector(sel), viewport);
  const local = await until('local tab physically covers prior portal area', async () => {
    const result = await probe('sample', beforeSwitch.points.slice(0, 5));
    for (const sample of result.Samples) {
      checkHit(sample, 'host');
      assert(!sample.Rgb.some((rgb) => Object.values(palette).some((color) => colorWithin(rgb, color))), JSON.stringify(sample));
    }
    return result;
  });
  record('local-tab', local);
  await clickHost(portalTab);
  const restored = await getPortal();
  if (restored.page !== portal) portal.close();
  portal = restored.page;
  portalPid = restored.pid;
  try {
    const count = (await portal.eval(() => window.fixtureClicks))?.filter(([id]) => id === 'visual-marker').length ?? 0;
    await prove('portal-reopened', count % 2 ? clicked : baseline);
    await probe('minimize');
    const minimized = await until('isolated ClipEX minimizes', async () => {
      const state = await probe('state');
      assert(state.Minimized && state.Responsive, `SC_MINIMIZE did not complete on the isolated UI thread: ${JSON.stringify(state)}`);
      return state;
    }, 8000);
    record('minimized', minimized);
    await probe('restore');
    await until('restored ClipEX returns to foreground', async () => {
      const state = await probe('foreground');
      return !state.Minimized && state.Foreground;
    }, 10000);
    const restoredWindow = await prove('restored', count % 2 ? clicked : baseline);
    await clickMarker(restoredWindow.points[0], count + 1);
    await prove('post-restore-trusted-click', count % 2 ? baseline : clicked);
    assert.deepEqual(await portal.eval(() => window.fixtureFaults), []);
    assert.deepEqual(portal.faults, []);
  } finally { portal.close(); }
  return { checks, palette, trustedInput: true, source: 'foreground-desktop/GetDC(NULL)+GetPixel', dpr: first.rect.dpr };
}
