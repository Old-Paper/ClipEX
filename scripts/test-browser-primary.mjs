// 职责：用实际生产探针证明主媒体不以抽屉首项代替。
// 输入：MyInstants 各试听入口、Pinterest 当前详情与推荐 Pin。
// 输出：主素材选择、明确 null、试听不产生下载及旧代次隔离断言。
import assert from 'node:assert/strict';
import test from 'node:test';
import { attach, browser, dispatch, entry, Event } from './sniffer-test-support.mjs';

const home = 'https://www.myinstants.com';
const sound = (name) => `${home}/media/sounds/${name}.mp3`;

test('MyInstants 动态 play、Audio、原型只确认实际试听且同次去重', async () => {
  const b = await browser(home);
  b.resources(entry(sound('recommendation')));
  b.drain();
  assert.equal(b.primary(), null);
  const first = new b.window.Audio(sound('first'));
  assert.ok(first instanceof b.window.Audio && first instanceof b.window.HTMLAudioElement);
  assert.equal(b.primary(), null);
  const result = Promise.resolve();
  first.result = result;
  assert.equal(first.play(), result);
  first.dispatch('playing', new Event(first, true));
  await result;
  b.drain();
  const played = () => b.items().filter((i) => i.role === 'played').map((i) => i.candidates[0]);
  assert.deepEqual(played(), [sound('first')]);
  assert.equal(b.primary(), b.items().at(-1).key);
  const late = b.window.Audio();
  b.window.play = function (src) { assert.equal(this, late); return this.play(); };
  await b.window.play.call(late, sound('site'));
  b.drain();
  assert.deepEqual(played(), [sound('first'), sound('site')]);
  const rejects = new b.window.Audio(sound('error'));
  rejects.result = Promise.reject(new Error('not allowed'));
  await assert.rejects(rejects.play(), /not allowed/);
  b.window.play = (src) => src;
  assert.equal(b.window.play(sound('never')), sound('never'));
  b.drain();
  assert.deepEqual(played(), [sound('first'), sound('site')]);
  assert.equal(b.quicks().length, 0);
});

test('详情官方链接优于实际试听；新 SPA 无现有媒体时清主项', async () => {
  const b = await browser(`${home}/en/instant/demo/`);
  const detail = attach(b.root, 'section', { id: 'instant-page' });
  attach(detail, 'button', { id: 'instant-page-button-element', 'data-url': sound('preview') });
  const actions = attach(detail, 'div', { id: 'instant-page-extra-buttons-container' });
  attach(actions, 'a', { download: '', href: `${sound('download')}?a=1` });
  await new b.window.Audio(sound('other')).play();
  b.drain();
  assert.equal(b.items().find((i) => i.key === b.primary()).candidates[0], `${sound('download')}?a=1`);
  detail.remove();
  b.window.history.pushState(null, '', '/en/index/us/');
  await b.ready();
  b.drain();
  assert.equal(b.primary(), null);
});

test('Pinterest 只在详情主容器可验证时从正确 Pin ID 取主视频', async () => {
  const b = await browser('https://www.pinterest.com/pin/30/');
  const data = attach(b.root, 'script', { type: 'application/json' });
  const h = ['1234567890abcdef1234567890abcdef', 'abcdefabcdefabcdefabcdefabcdefab'];
  const url = (i) => `https://v1.pinimg.com/videos/${h[i]}.mp4`;
  data.textContent = JSON.stringify([31, 30].map((n, i) => ({ id: String(n), video_list: { V_1080: { url: url(i) } } })));
  const rival = attach(b.root, 'section', { 'data-pin-id': '31' });
  attach(rival, 'video', { src: url(0) });
  b.drain();
  assert.equal(b.primary(), null);
  const main = attach(b.root, 'section', { 'data-test-id': 'pin-closeup', 'data-pin-id': '30' });
  attach(main, 'video', { src: url(1) });
  b.mutate([{ type: 'childList', target: b.root, addedNodes: [main] }]);
  b.drain();
  assert.equal(b.items().find((i) => i.key === b.primary()).candidates[0], url(1));
  assert.notEqual(b.items().find((i) => i.pin_id === '31').key, b.primary());
  main.remove();
  b.mutate([{ type: 'childList', target: b.root, addedNodes: [] }]);
  b.drain();
  assert.equal(b.primary(), null);
});

test('Pinterest 流媒体显式激活后才选作主项，复用节点即失效', async () => {
  const b = await browser('https://www.pinterest.com/');
  const card = attach(b.root, 'section', { 'data-pin-id': '30' });
  const source = 'https://v1.pinimg.com/videos/1234567890abcdef1234567890abcdef.mp4';
  const video = attach(card, 'video', { src: source });
  b.drain();
  dispatch(b, 'click', video, false);
  b.drain();
  assert.equal(b.primary(), null);
  assert.equal(dispatch(b, 'click', video, true).prevented, undefined);
  b.drain();
  assert.equal(b.items().find((item) => item.key === b.primary()).candidates[0], source);
  assert.equal(b.quicks().length, 0);
  card.setAttribute('data-pin-id', '31');
  b.mutate([{ type: 'attributes', target: card, addedNodes: [] }]);
  b.drain();
  assert.equal(b.primary(), null);
});
