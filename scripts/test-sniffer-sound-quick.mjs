// 职责：离线验证隔离素材网探针、候选排序和一键保存边界。
// 输入：原生注入顺序下的生产 JS 源文件及合成浏览器事件。
// 输出：可用 node --test 重跑的断言；不发起外网请求。
import assert from 'node:assert/strict';
import test from 'node:test';
import { attach, browser, dispatch, entry, shadows } from './sniffer-test-support.mjs';
const site = 'https://www.myinstants.com';
const list = `${site}/en/index/us/`;
const detail = `${site}/en/instant/chime-123/`;
const quicks = (b) => b.messages.filter((m) => m.kind === 'quick');
const saveButton = (node) => shadows(node)[0]?.testShadow.children[0];
const status = (node) => shadows(node)[0]?.testShadow.children[1];
const click = (b, target, trusted = true) => dispatch(b, 'click', target, trusted);
function listingCard(parent, title, path, property = 'onclick') {
  const card = attach(parent, 'div', { class: 'instant' });
  const play = attach(card, 'button', { class: 'small-button', [property]: `play('${path}', 'loader-123', 'chime-123')` });
  const titleLink = attach(card, 'a', { class: 'instant-link link-secondary', href: '/en/instant/chime-123/' });
  titleLink.textContent = title;
  return { card, play, titleLink };
}
function detailSound(parent, href) {
  const box = attach(parent, 'div', { id: 'content' }); // No main/article wrapper on the published page.
  attach(box, 'h1', { id: 'instant-page-title' }).textContent = 'Chime:   Bells?';
  const playBox = attach(box, 'div', { id: 'instant-page-button' });
  const play = attach(playBox, 'button', { id: 'instant-page-button-element', class: 'large-button',
    'data-url': '/media/sounds/sample-preview.mp3', onclick: `play('/media/sounds/sample-preview.mp3', 'loader-', 'chime-123')` });
  const actions = attach(box, 'div', { id: 'instant-page-extra-buttons-container' });
  attach(actions, 'a', { href: '/add/123/', class: 'instant-page-extra-button btn btn-primary' });
  attach(actions, 'button', { onclick: `share('Chime: Bells?', '${detail}', '/media/sounds/sample-preview.mp3', 'chime-123')` });
  const original = attach(actions, 'a', { href, download: '', target: '_blank', class: 'instant-page-extra-button btn btn-primary' });
  const icon = attach(original, 'img', { src: '/media/images/icons/save.svg' });
  attach(actions, 'a', { href: 'wavelink://sound/load?name=Chime&url=' });
  return { actions, box, original, play, icon };
}

test('MyInstants 列表及动态追加保留站点播放，可信快存阻止冒泡', async () => {
  const b = await browser(list);
  const results = attach(attach(b.root, 'div', { id: 'instants_container' }), 'div', { class: 'instants result-page' });
  const { card, play, titleLink } = listingCard(results, ' ../Chime: Bell? ', '/media/sounds/chime.mp3');
  const fake = attach(results, 'button', { class: 'clipex-save-sound' });
  b.drain();
  const injected = saveButton(card);
  assert.equal(b.items().find((i) => i.name === '_Chime_ Bell_.mp3')?.label, '../Chime: Bell?');
  const bad = listingCard(results, 'Cross-origin', 'https://myinstants.com/media/sounds/cross.mp3').card;
  const added = listingCard(results, 'Beep', `${site}/media/sounds/beep.mp3`, 'onmousedown').card;
  b.mutate([{ type: 'childList', target: results, addedNodes: [bad, added] }]);
  b.drain();
  assert.equal(saveButton(bad), undefined);
  assert.ok(saveButton(added));
  const bubbled = [];
  b.window.addEventListener('click', (event) => bubbled.push(event.target));
  for (const event of [click(b, injected, false), click(b, fake), click(b, play), click(b, titleLink)]) {
    assert.equal(event.prevented, undefined);
  }
  assert.deepEqual(bubbled, [fake, play, titleLink]);
  assert.equal(quicks(b).length, 0);
  assert.ok(click(b, injected).stopped);
  assert.equal(bubbled.length, 3);
  const request = quicks(b)[0];
  assert.match(request.request_id, /^[\w-]{1,64}$/);
  assert.deepEqual(request.items[0].candidates, [`${site}/media/sounds/chime.mp3`]);
  assert.equal(injected.textContent, '保存中…');
  assert.ok(click(b, injected).prevented);
  assert.equal(quicks(b).length, 1);
  await b.feedback(request, 'saved');
  assert.equal(injected.textContent, '✓ 已保存');
});

test('MyInstants 详情快存和原站图标共用带查询参数的下载地址、名称和失败状态', async () => {
  const b = await browser(detail);
  const href = '/media/sounds/chime%20full.mp3?download=1&v=2';
  const { actions, box, original, play, icon } = detailSound(b.root, href);
  const { card: recommended } = listingCard(box, 'Other sound', '/media/sounds/other.mp3');
  b.drain();
  const button = saveButton(actions);
  assert.ok(button);
  assert.equal(saveButton(play.parentElement), undefined);
  assert.ok(saveButton(recommended));
  assert.equal(click(b, icon, false).prevented, undefined);
  assert.ok(click(b, icon).stopped);
  assert.equal(button.textContent, '保存中…');
  const first = quicks(b)[0];
  assert.deepEqual(first.items[0].candidates, [`${site}${href}`]);
  assert.equal(first.items[0].name, 'Chime_ Bells_.mp3');
  assert.equal(first.items[0].label, 'Chime: Bells?');
  assert.ok(click(b, original).prevented);
  assert.equal(quicks(b).length, 1);
  const failure = '请先挂载素材库，再保存音效。';
  await b.feedback(first, 'failed', failure);
  assert.equal(button.disabled, false);
  assert.equal(button.textContent, '保存失败，重试');
  assert.equal(status(actions).textContent, failure);
  assert.ok(click(b, button).prevented);
  assert.equal(status(actions).textContent, '');
  const retry = quicks(b)[1];
  assert.notEqual(retry.request_id, first.request_id);
  assert.deepEqual(retry.items, first.items);
  await b.feedback(retry, 'saved');
  assert.equal(button.textContent, '✓ 已保存');
});

test('MyInstants 详情原站链接不安全时不拦截，快存不使用失效的旧地址', async () => {
  const b = await browser(detail);
  const { actions, original, icon } = detailSound(b.root, '/media/sounds/first.mp3');
  b.drain();
  original.setAttribute('href', 'https://myinstants.com/media/sounds/cross.mp3');
  assert.equal(click(b, icon).prevented, undefined);
  assert.ok(click(b, saveButton(actions)).prevented);
  assert.equal(quicks(b).length, 0);
  assert.match(status(actions).textContent, /原站 MP3 下载链接/);
  const foreign = attach(actions, 'a', { href: '/media/sounds/another.mp3' });
  assert.equal(click(b, foreign).prevented, undefined);
  original.setAttribute('href', '/media/sounds/updated.mp3?exact=1');
  assert.ok(click(b, saveButton(actions)).prevented);
  assert.deepEqual(quicks(b)[0].items[0].candidates, [`${site}/media/sounds/updated.mp3?exact=1`]);
});

test('MyInstants 延迟出现的原站下载与非详情音频元素仍可快存', async () => {
  const b = await browser(detail);
  const { actions, box, original } = detailSound(b.root, '/media/sounds/chime.mp3');
  original.remove();
  b.drain();
  assert.equal(saveButton(actions), undefined);
  const fresh = attach(actions, 'a', { href: '/media/sounds/new.mp3', download: '' });
  b.mutate([{ type: 'childList', target: actions, addedNodes: [fresh] }]);
  b.drain();
  assert.ok(saveButton(actions));
  const secondary = attach(box, 'div', { class: 'instant-card' });
  const audio = attach(secondary, 'audio', { src: '/media/sounds/beep.mp3' });
  b.mutate([{ type: 'childList', target: box, addedNodes: [secondary] }]);
  b.drain();
  assert.ok(saveButton(secondary));
  assert.equal(click(b, audio).prevented, undefined);
  const direct = attach(secondary, 'a', { href: '/media/sounds/beep.mp3' });
  assert.ok(click(b, direct).prevented); // 初次扫描之前同样能处理真实链接。
  assert.equal(quicks(b)[0].items[0].name, 'beep.mp3');
});

test('MyInstants 快存不受 200 候选上限影响，原生确认超时可重试且换页取消计时', async () => {
  const b = await browser(list);
  b.resources(...Array.from({ length: 200 }, (_, i) => entry(`https://cdn.test/${i}.jpg`)));
  const { card } = listingCard(b.root, 'Chime', '/media/sounds/chime.mp3');
  b.drain();
  assert.equal(b.items().length, 200);
  const button = saveButton(card);
  assert.ok(click(b, button).prevented);
  const first = quicks(b)[0];
  for (let i = 0; i < 3; ++i) { b.tick(2000); b.drain(); }
  assert.equal(button.textContent, '保存中…');
  const probes = b.messages.filter(m => m.kind === 'status');
  assert.equal(probes.length, 3);
  for (const probe of probes) {
    assert.equal(probe.request_id, first.request_id);
    assert.deepEqual(Object.keys(probe).sort(), ['doc_id','epoch','kind','nav_nonce','page','request_id','tab_id','v']);
  }
  b.tick(2000);
  b.drain();
  assert.match(status(card).textContent, /未收到 ClipEX 的保存确认/);
  assert.equal(button.disabled, false);
  click(b, button);
  const second = quicks(b)[1];
  await b.feedback(first, 'saved');
  assert.equal(button.textContent, '保存中…');
  await b.feedback(second, 'downloading');
  assert.equal(b.watchdogs(), 1);
  b.tick(6000);
  b.drain();
  assert.equal(button.textContent, '保存中…');
  await b.feedback(second, 'failed');
  click(b, button);
  assert.equal(b.watchdogs(), 1);
  b.window.history.replaceState(null, '', '/en/instant/new/');
  assert.equal(b.watchdogs(), 0);
  assert.equal(click(b, button).prevented, undefined);
  assert.equal(quicks(b).length, 3);
});

test('同 MP3 换壳与双卡同步、恢复可见时仅补领、无 asset_id 不算成功', async () => {
  const b = await browser(list);
  const old = listingCard(b.root, 'Chime', '/media/sounds/chime.mp3');
  b.drain();
  click(b, saveButton(old.card));
  const [req] = b.quicks();
  old.card.remove();
  const next = listingCard(b.root, 'New title', '/media/sounds/chime.mp3');
  const copy = listingCard(b.root, 'An alias', '/media/sounds/chime.mp3');
  b.mutate([{ type: 'childList', target: b.root, addedNodes: [next.card, copy.card] }]);
  b.drain();
  assert.equal(saveButton(next.card).textContent, '保存中…');
  assert.equal(saveButton(copy.card).disabled, true);
  shadows(next.card)[0].remove();
  b.mutate([{ type: 'childList', target: next.card, addedNodes: [] }]);
  b.drain();
  assert.equal(saveButton(next.card).disabled, true);
  click(b, saveButton(next.card));
  await b.feedback(req, 'accepted');
  b.window.document.visibilityState = 'hidden';
  dispatch(b, 'visibilitychange', b.root);
  for (let i = 0; i < 5; ++i) { b.tick(60000); b.drain(); }
  assert.equal(saveButton(next.card).textContent, '保存中…');
  assert.equal(b.watchdogs(), 0);
  assert.equal(b.messages.some(m => m.kind === 'status'), false);
  b.window.document.visibilityState = 'visible';
  dispatch(b, 'visibilitychange', b.root);
  dispatch(b, 'visibilitychange', b.root);
  assert.equal(b.messages.filter(m => m.kind === 'status' && m.request_id === req.request_id).length, 1);
  await b.feedback(req, 'saved', '', true, null);
  assert.equal(saveButton(next.card).textContent, '保存中…');
  await b.feedback(req, 'saved');
  for (const c of [next, copy]) {
    assert.equal(saveButton(c.card).textContent, '✓ 已保存');
    assert.equal(saveButton(c.card).disabled, true);
    click(b, saveButton(c.card));
  }
  assert.equal(b.quicks().length, 1);
  await b.ready();
  b.drain();
  assert.equal(saveButton(next.card).textContent, '↓ 保存');
  await b.feedback(req, 'saved');
  assert.equal(saveButton(next.card).disabled, false);
});

test('超时后尚未重试可认领迟到终态，不再误报保存失败', async () => {
  const b = await browser(list);
  const { card } = listingCard(b.root, 'Late', '/media/sounds/late.mp3');
  b.drain();
  const button = saveButton(card);
  click(b, button);
  const [req] = b.quicks();
  for (let i = 0; i < 4; ++i) { b.tick(2000); b.drain(); }
  assert.equal(button.textContent, '保存失败，重试');
  await b.feedback(req, 'duplicate');
  assert.equal(button.textContent, '✓ 已在库中');
  assert.equal(button.disabled, true);
  assert.equal(b.quicks().length, 1);
});
