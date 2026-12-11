// 职责：对真实 WebView2 输入和已渲染卡片执行版权标识交互、外观及过滤断言。
// 输入：隔离 Release 的 CDP 会话与合成库在各阶段的预期资产状态。
// 输出：可信点击、SVG 颜色及无文字、网格与列表布局、悬停和过滤证据。
import assert from 'node:assert/strict';
import { observeGeometry } from './copyright-badge-live-geometry.mjs';
import { automaticCopyrightLabel } from '../src/lib/copyrightStatus.ts';

const lane = '[data-grid-lane="browse"]';
const id = name => `[data-testid="${name}"]`;
const asset = name => `${lane} [data-asset-id][aria-label=${JSON.stringify(name)}]`;
const badge = id('asset-copyright-badge');
const valid = Object.entries({
  copyright_free: ['无版权（CC0 / 免证）', 'rgb(16, 185, 129)', 'lucide-check-circle-2'],
  licensed_with_cert: ['有证书（已持授权）', 'rgb(56, 189, 248)', 'lucide-file-check-2'],
  licensed_missing_cert: ['缺证书（待补凭证）', 'rgb(245, 158, 11)', 'lucide-file-warning'],
  attribution_required: ['需署名（CC-BY）', 'rgb(167, 139, 250)', 'lucide-at-sign'],
  non_commercial: ['限非商（禁盈利）', 'rgb(251, 146, 60)', 'lucide-shield-alert'],
  copyrighted: ['有版权（高风险）', 'rgb(239, 68, 68)', 'lucide-copyright'],
  unknown_pending: ['待核实（来源不明）', 'rgb(148, 163, 184)', 'lucide-help-circle'],
});
const audio = ['tone-330.wav', 'tone-660.wav'];
const video = ['motion-bars.mp4', 'motion-rgb.mp4'];
const picture = 'reference.png';
const initial = Object.fromEntries([...audio, ...video, picture].map(name => [name, null]));
const selected = names => [...names].sort();

export async function activateLibrary(page, rootId) {
  const root = `[data-root-id="${rootId}"]`;
  await page.click(root);
  await page.wait('fixture library and decoded file thumbnails', (gallery, names) => {
    const cards = [...document.querySelectorAll(`${gallery} [data-asset-id]`)];
    return cards.length === names.length && cards.every(node => {
      const thumb = node.querySelector('[data-thumb] > img');
      return names.includes(node.getAttribute('aria-label')) && thumb?.complete && thumb.naturalWidth > 0;
    });
  }, lane, Object.keys(initial));
  await page.eval(() => {
    window.__copyrightTrustedInput = [];
    for (const type of ['click', 'contextmenu']) {
      window.addEventListener(type, event => {
        if (!(event.target instanceof Element)) return;
        const testId = event.target.closest('[data-testid]')?.getAttribute('data-testid');
        const card = event.target.closest('[data-asset-id]')?.getAttribute('aria-label');
        if (testId?.includes('copyright') || card) window.__copyrightTrustedInput.push({ type, trusted: event.isTrusted, ctrl: event.ctrlKey, testId, card });
      }, true);
    }
  });
}

export async function assertCards(page, expected) {
  const entries = Object.entries(expected).sort(([a], [b]) => a.localeCompare(b));
  const cards = await page.wait(`visible cards and badges ${JSON.stringify(expected)}`, (gallery, entries, badgeCss) => {
    const area = document.querySelector(gallery);
    if (!area || (!entries.length && !area.textContent.includes('当前筛选下没有素材'))) return false;
    const cards = [...area.querySelectorAll('[data-asset-id]')].map(node => {
      const mark = node.querySelector(badgeCss);
      const icon = mark?.matches('svg') ? mark : mark?.querySelector('svg');
      const image = node.querySelector('[data-thumb] > img');
      return { name: node.getAttribute('aria-label'), id: node.dataset.assetId,
        mark: mark?.dataset.copyrightStatus ?? null, basis: mark?.dataset.copyrightBasis ?? null, badges: node.querySelectorAll(badgeCss).length,
        title: mark?.getAttribute('title'), label: mark?.getAttribute('aria-label'), icon: icon?.tagName,
        glyph: icon?.getAttribute('class'), stroke: icon && getComputedStyle(icon).stroke,
        text: mark?.textContent, width: icon?.getBoundingClientRect().width,
        decoded: !!(image?.complete && image.naturalWidth > 0), naturalWidth: image?.naturalWidth,
        naturalHeight: image?.naturalHeight };
    }).sort((a, b) => a.name.localeCompare(b.name));
    return cards.length === entries.length && cards.every((card, i) => card.name === entries[i][0] && card.mark === entries[i][1] && card.decoded) ? cards : false;
  }, lane, entries, badge);
  const presentation = new Map(valid);
  for (const card of cards) {
    if (!card.mark) assert.equal(card.badges, 0, `Unmarked card ${card.name} must not render a badge`);
    else {
      const [manualLabel, color, glyph] = presentation.get(card.mark);
      const source = card.name === audio[1] ? 'pixabay' : card.name === video[1] ? 'pexels' : null;
      const label = card.basis === 'automatic' ? automaticCopyrightLabel(card.mark, source) : manualLabel;
      assert.deepEqual([card.badges, card.title, card.label, card.icon, card.stroke, card.text], [1, label, label, 'svg', color, '']);
      assert(card.width >= 10 && card.width <= 24, `Expected icon-sized badge: ${JSON.stringify(card)}`);
      assert(card.glyph.split(/\s+/).includes(glyph), `Expected ${glyph} on ${card.name} (${card.mark})`);
    }
  }
  return cards;
}

async function mouse(page, target, { button = 'left', modifiers = 0 } = {}) {
  const rect = await page.wait(`actionable ${button} input ${target}`, selector => {
    const node = document.querySelector(selector);
    if (!node) return false;
    node.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const { left, top, width, height } = node.getBoundingClientRect();
    const point = { x: Math.round(left + width * 0.4), y: Math.round(top + height * 0.45) };
    return width > 0 && height > 0 && node.contains(document.elementFromPoint(point.x, point.y)) && point;
  }, target);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...rect, modifiers });
  await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...rect, button, clickCount: 1, modifiers });
  await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...rect, button, clickCount: 1, modifiers });
}

async function selectionIs(page, names) {
  await page.wait(`selected ${names.join(', ')}`, (gallery, expected) => {
    const items = [...document.querySelectorAll(`${gallery} [data-asset-id][data-selected="true"]`)];
    return JSON.stringify(items.map(node => node.getAttribute('aria-label')).sort()) === JSON.stringify(expected);
  }, lane, selected(names));
}

async function menu(page, name, mark, eligibleCount) {
  await mouse(page, `${asset(name)} [data-thumb]`, { button: 'right' });
  const entry = id('asset-copyright-menu');
  if (eligibleCount) {
    const label = await page.wait('mixed selection copyright count', selector => document.querySelector(selector)?.textContent, entry);
    assert.equal(label, `版权标识 ▸（${eligibleCount} 项音视频）`);
  }
  await page.click(entry);
  await page.click(id(mark ? `asset-copyright-set-${mark}` : 'asset-copyright-clear'));
}

async function inspectorState(page, mark) {
  const state = id('inspector-copyright-status');
  await page.wait(`single inspector badge state ${mark}`, (selector, wanted) => {
    const node = document.querySelector(selector);
    return !!node && (node.dataset.copyrightStatus ?? null) === wanted;
  }, state, mark);
  const options = await page.eval(selector => [...document.querySelectorAll(`${selector} button[data-testid^="inspector-copyright-"]`)].map(node => ({
    id: node.dataset.testid, pressed: node.getAttribute('aria-pressed'), title: node.title, label: node.getAttribute('aria-label'),
  })), state);
  assert.equal(options.length, valid.length);
  for (const [token, [label]] of valid) {
    assert.deepEqual(options.find(item => item.id === `inspector-copyright-${token}`),
      { id: `inspector-copyright-${token}`, pressed: String(mark === token), title: label, label });
  }
}

export async function inspect(page, name, mark) {
  await mouse(page, `${asset(name)} [data-thumb]`);
  await selectionIs(page, [name]);
  await inspectorState(page, mark);
}

async function setLayout(page, chosen) {
  const selector = `${lane}[data-asset-layout="${chosen}"]`;
  if (await page.eval(sel => !!document.querySelector(sel), selector)) return;
  await page.click('button[title="视图与卡片"]');
  const index = chosen === 'grid' ? 1 : 2;
  await page.click(`fieldset[aria-label="布局"] label:nth-of-type(${index}) input[type="radio"]`);
  await page.wait(`gallery changed to ${chosen}`, sel => !!document.querySelector(sel), selector);
  await escape(page);
}

async function escape(page) {
  const key = { key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 };
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', ...key });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
}

export async function filters(page, expected) {
  const selections = [['licensed_with_cert'], ['non_commercial'], ['unknown_pending'], ['copyright_free'], ['unmarked'], ['licensed_with_cert', 'unmarked']];
  const trigger = id('copyright-filter');
  const result = {};
  for (const statuses of selections) {
    const options = statuses.map(status => id(`copyright-filter-${status}`));
    await page.click(trigger);
    for (const option of options) await page.click(option);
    await escape(page);
    const subset = Object.fromEntries(Object.entries(expected).filter(([name, mark]) => name !== picture && statuses.includes(mark ?? 'unmarked')));
    const matches = await assertCards(page, subset);
    result[statuses.join('+')] = matches.map(({ name }) => name);
    await page.click(trigger);
    for (const option of options) await page.click(option);
    await escape(page);
    await assertCards(page, expected);
  }
  return result;
}

export async function exercise(page) {
  const expected = { ...initial };
  await mouse(page, `${asset(audio[0])} [data-thumb]`);
  await mouse(page, `${asset(video[0])} [data-thumb]`, { modifiers: 2 });
  await selectionIs(page, [audio[0], video[0]]);
  await menu(page, video[0], 'copyright_free');
  expected[audio[0]] = expected[video[0]] = 'copyright_free';
  await assertCards(page, expected);
  await selectionIs(page, [audio[0], video[0]]);
  await menu(page, audio[0], null);
  expected[audio[0]] = expected[video[0]] = null;
  await assertCards(page, expected);

  await inspect(page, audio[0], null);
  const rendered = [];
  for (const [token] of valid) {
    await page.click(id(`inspector-copyright-${token}`));
    await inspectorState(page, token);
    expected[audio[0]] = token;
    const cards = await assertCards(page, expected);
    rendered.push(cards.find(({ name }) => name === audio[0]));
  }
  await page.click(id('inspector-copyright-unknown_pending'));
  expected[audio[0]] = null;
  await inspectorState(page, null);
  await assertCards(page, expected);

  await mouse(page, `${asset(picture)} [data-thumb]`, { modifiers: 2 });
  await selectionIs(page, [audio[0], picture]);
  await menu(page, audio[0], 'licensed_with_cert', 1);
  expected[audio[0]] = 'licensed_with_cert';
  await assertCards(page, expected);
  await inspect(page, audio[0], 'licensed_with_cert');
  await menu(page, video[0], 'non_commercial');
  expected[video[0]] = 'non_commercial';
  await inspect(page, video[1], null);
  const keyboardStatus = id('inspector-copyright-unknown_pending');
  assert(await page.eval(selector => {
    const button = document.querySelector(selector);
    button?.focus();
    return !!button && document.activeElement === button;
  }, keyboardStatus), 'Expected focus on the copyright status button');
  await page.enter();
  expected[video[1]] = 'unknown_pending';
  await inspectorState(page, 'unknown_pending');
  assert.equal(await page.eval(() => !!document.querySelector('[aria-label="快速预览"]')), false, 'Inspector Enter opened QuickLook');
  await assertCards(page, expected);

  await mouse(page, `${asset(picture)} [data-thumb]`, { button: 'right' });
  await page.wait('image context menu without copyright action', (entry) => {
    const menu = document.querySelector('[role="menu"]');
    return !!menu && !menu.querySelector(entry);
  }, id('asset-copyright-menu'));
  await escape(page);
  assert.equal(await page.eval(sel => !!document.querySelector(sel), id('inspector-copyright-status')), false, 'Image must not have copyright controls');

  const geometry = {};
  for (const layout of ['grid', 'list']) {
    await setLayout(page, layout);
    await assertCards(page, expected);
    geometry[layout] = await observeGeometry(page, [asset(audio[0]), asset(video[0])]);
  }
  await setLayout(page, 'grid');
  const query = await filters(page, expected);
  const trusted = await page.eval(() => window.__copyrightTrustedInput);
  assert(trusted.every(event => event.trusted), 'Observed synthetic DOM input');
  assert(trusted.some(event => event.ctrl && event.type === 'click' && event.card === video[0]));
  assert(trusted.some(event => event.type === 'contextmenu' && event.card === video[0]));
  assert(trusted.some(event => event.type === 'click' && event.testId === 'asset-copyright-clear'));
  assert(trusted.some(event => event.type === 'click' && event.testId === 'inspector-copyright-unknown_pending'));
  return { expected, rendered, geometry, filters: query, trustedInputEvents: trusted.length };
}

export async function exerciseAutomatic(page, expected, assets, saveRights) {
  const audioName = audio[1], videoName = video[1];
  const title = 'PIXABAY CONTENT LICENSE CERTIFICATE Fixture';
  const record = (name, platform, url, sourceId, label) => ({ asset_id: assets[name], license_status: 'royalty_free',
    source_platform: platform, author_name: '', source_url: url, source_asset_id: sourceId, license_label: label, downloaded_at: 1700000000000 });
  await saveRights(record(audioName, 'pixabay', 'https://pixabay.com/music/fixture-1234/', '1234', 'Pixabay Content License'));
  await saveRights(record(videoName, 'pexels', 'https://www.pexels.com/video/fixture-4321/', '4321', 'Pexels License'));
  const auto = { ...expected, [audioName]: 'licensed_missing_cert' };
  await assertCards(page, auto);
  await mouse(page, `${asset(audioName)} [data-thumb]`);
  await selectionIs(page, [audioName]);
  await page.click(id('rights-certificate-status'));
  await page.click(id('rights-certificate-text'));
  await page.send('Input.insertText', { text: title });
  await page.click(id('rights-save-certificate'));
  auto[audioName] = 'licensed_with_cert';
  await assertCards(page, auto);
  await menu(page, audioName, 'unknown_pending');
  await assertCards(page, { ...auto, [audioName]: 'unknown_pending' });
  await menu(page, audioName, null);
  await assertCards(page, auto);
  await menu(page, videoName, null);
  auto[videoName] = 'copyright_free';
  const cards = await assertCards(page, auto);
  assert.deepEqual(cards.filter(({ basis }) => basis === 'automatic').map(({ name }) => name).sort(), [audioName, videoName].sort());
  return auto;
}
