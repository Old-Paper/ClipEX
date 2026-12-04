// 职责：用生产探针回归 Pinterest 观测、唯一浮钮和复用安全。
// 输入：合成首屏 JSON、fetch、XHR、CDN 和 Shadow 夹具。
// 输出：同 Pin 排序、原生回执、DOM 不改和严格目标断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { attach, browser, dispatch, entry, Event, shadows } from './sniffer-test-support.mjs';

const home = 'https://www.pinterest.com/';
const hashes = ['1234567890abcdef1234567890abcdef', 'abcdefabcdefabcdefabcdefabcdefab'];
const img = (size, index = 0) => `https://i.pinimg.com/${size}/12/34/56/${hashes[index]}.jpg?q=1`;
const video = (suffix, index = 0) => `https://v1.pinimg.com/videos/${hashes[index]}${suffix}`;
const pin = (id, index) => ({ id, images: { orig: { url: img('originals', index) } }, videos: { video_list: {
  V_480: { url: video('_480.mp4', index), height: 480 },
  V_1080: { url: video('.mp4', index), height: 1080 },
  HLS: { url: video('.m3u8', index) },
} } });
function appendPanel(b, id, index, { detail = false, withVideo = false } = {}) {
  const card = attach(b.root, 'div', { 'data-test-id': detail ? 'pin-closeup-image' : 'pin', 'data-pin-id': id });
  const image = attach(card, 'img', { src: img('236x', index) });
  if (withVideo) attach(card, 'video', { src: video('.mp4', index), poster: img('236x', index) });
  return { card, image };
}
function inline(b, data) {
  attach(b.root, 'script', { id: '__PWS_DATA__' }).textContent = `window.__PWS_DATA__ = ${JSON.stringify(data)};`;
}

test('前置网络 Hook 透明；只读同源有限 JSON，保留最高 MP4 与同哈希 HLS', async () => {
  const url = `${home}resource/PinResource/get/`;
  const text = JSON.stringify({ data: pin('30', 0) });
  const original = {
    url,
    headers: new Headers({ 'content-type': 'application/json' }),
    text: async () => text,
    clone() { return new Response(new TextEncoder().encode(text)); },
  };
  const fetch = Promise.resolve(original);
  const b = await browser(`${home}pin/30/`, { fetch: () => fetch });
  assert.equal(b.window.fetch(url), fetch);
  assert.match(await original.text(), /V_1080/);
  await new Promise(setImmediate);
  const x = new b.xhr();
  x.open('GET', url);
  x.responseURL = url;
  x.type = 'application/json; charset=utf-8';
  x.responseType = 'json';
  x.response = { data: pin('31', 1) };
  x.dispatch('load', new Event(x, false));
  b.drain();
  assert.ok(!b.items().some((item) => item.pin_id === '31'));
  x.dispatch('load', new Event(x, true));
  b.drain();
  assert.deepEqual(b.items().filter((item) => item.kind === 'video').map((item) => [item.pin_id, ...item.candidates]), [
    ['30', video('.mp4'), video('_480.mp4'), video('.m3u8')],
    ['31', video('.mp4', 1), video('_480.mp4', 1), video('.m3u8', 1)],
  ]);
});

test('首屏 JSON 和瀑布流不串 Pin，浮钮移入不消失且只发送一次', async () => {
  const b = await browser(home);
  inline(b, { feed: [pin('31', 1), pin('30', 0)] });
  const { card, image } = appendPanel(b, '30', 0);
  const { card: adjacent } = appendPanel(b, '31', 1);
  const before = card.children.slice();
  b.drain();
  assert.equal(b.primary(), null);
  dispatch(b, 'pointerover', image);
  b.drain();
  const [host] = shadows(b.root);
  assert.equal(host.parentElement, b.root);
  assert.equal(host.shadowRoot, null);
  assert.equal(host.style.display, 'block');
  const [button] = host.testShadow.children;
  dispatch(b, 'pointerout', image);
  dispatch(b, 'pointerover', button);
  b.tick(200);
  b.drain();
  assert.equal(host.style.display, 'block');
  dispatch(b, 'click', button, false);
  assert.equal(b.quicks().length, 0);
  const click = dispatch(b, 'click', button);
  assert.ok(click.prevented && click.stopped);
  dispatch(b, 'click', button);
  const [request] = b.quicks();
  assert.equal(b.quicks().length, 1);
  assert.deepEqual(request.items[0].candidates, [video('.mp4'), video('_480.mp4'), video('.m3u8')]);
  assert.equal(request.items[0].pin_id, '30');
  await b.feedback(request, 'saved', '', false);
  assert.equal(button.textContent, '保存中…');
  await b.feedback(request, 'accepted');
  b.tick(6000);
  b.drain();
  assert.equal(button.textContent, '保存中…');
  dispatch(b, 'pointerover', adjacent);
  b.drain();
  assert.equal(button.textContent, '↓ 保存');
  await b.feedback(request, 'saved');
  assert.equal(button.textContent, '↓ 保存');
  dispatch(b, 'pointerover', image);
  b.drain();
  assert.equal(button.textContent, '✓ 已保存');
  assert.deepEqual(card.children, before);
  assert.deepEqual(shadows(b.root).map(node => node.getAttribute('data-clipex-control')), ['pin', 'pin-receipt']);
});

test('无 JSON 时三候选同路径，复用节点点击前重读且未经握手不提交', async () => {
  const b = await browser(home, { auto: false });
  const { card, image } = appendPanel(b, '30', 0);
  attach(b.root, 'img', { src: img('originals', 1), alt: 'avatar' });
  b.resources(entry(img('75x75', 1)), entry('https://pinimg.com.evil.test/736x/12/34/56/hash.jpg'));
  dispatch(b, 'pointerover', image);
  b.drain();
  const [button] = shadows(b.root)[0].testShadow.children;
  assert.equal(button.disabled, true);
  dispatch(b, 'click', button);
  assert.equal(b.quicks().length, 0);
  await b.ready();
  b.drain();
  assert.equal(button.disabled, false);
  assert.equal(b.items().length, 1);
  card.setAttribute('data-pin-id', '31');
  image.setAttribute('src', img('236x', 1));
  dispatch(b, 'click', button);
  assert.equal(b.quicks().length, 0);
  b.drain();
  dispatch(b, 'click', button);
  assert.deepEqual(b.quicks()[0].items[0].candidates, [img('originals', 1), img('736x', 1), img('236x', 1)]);
  card.rect = { left: 10, right: 210, top: -210, bottom: -10, width: 200, height: 200 };
  b.window.dispatch('scroll', new Event(b.window));
  b.drain();
  assert.equal(shadows(b.root)[0].style.display, 'none');
});

test('实际视频身份与 Pin 映射不能互相顶替；禁止误下 poster', async () => {
  const b = await browser(home);
  inline(b, pin('31', 1));
  const { card } = appendPanel(b, '30', 0, { withVideo: true });
  // 未知 blob 不得以邻卡视频或 poster 代替当前视频。
  card.querySelector('video').setAttribute('src', 'blob:https://www.pinterest.com/unknown');
  b.drain();
  dispatch(b, 'pointerover', card);
  b.drain();
  const [button] = shadows(b.root)[0].testShadow.children;
  assert.equal(button.disabled, true);
  dispatch(b, 'click', button);
  assert.equal(b.quicks().length, 0);
});

test('Pin 换壳、离开浮钮后原卡仍可见，旧回执不覆盖重试，同媒体异 Pin 不串', async () => {
  const b = await browser(home);
  const first = appendPanel(b, '30', 0);
  b.drain();
  dispatch(b, 'pointerover', first.card);
  b.drain();
  const rootButton = () => b.root.querySelector('[data-clipex-control="pin"]').testShadow.children[0];
  const badges = () => b.root.querySelectorAll('[data-clipex-control="pin-receipt"]');
  dispatch(b, 'click', rootButton());
  const [req] = b.quicks();
  first.card.remove();
  const next = appendPanel(b, '30', 0);
  const other = appendPanel(b, '31', 0);
  b.mutate([{ type: 'childList', target: b.root, addedNodes: [next.card, other.card] }]);
  b.drain();
  assert.equal(badges().length, 1);
  assert.equal(badges()[0].getAttribute('data-clipex-state'), 'saving');
  assert.ok(!next.card.children.some(n => n.testShadow));
  await b.feedback(req, 'failed', '目录不可用');
  b.drain();
  assert.match(badges()[0].testShadow.children[0].textContent, /目录不可用/);
  dispatch(b, 'pointerover', next.card);
  b.drain();
  assert.equal(rootButton().disabled, false);
  dispatch(b, 'click', rootButton());
  const retry = b.quicks()[1];
  await b.feedback(req, 'saved');
  assert.equal(rootButton().textContent, '保存中…');
  await b.feedback(retry, 'duplicate');
  assert.equal(rootButton().textContent, '✓ 已在库中');
  assert.equal(rootButton().disabled, true);
  dispatch(b, 'click', rootButton());
  assert.equal(b.quicks().length, 2);
  dispatch(b, 'pointerover', other.card);
  b.drain();
  assert.equal(rootButton().textContent, '↓ 保存');
});
