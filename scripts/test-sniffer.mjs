// 职责：离线验证隔离素材网探针、候选排序和一键保存边界。
// 输入：原生注入顺序下的生产 JS 源文件及合成浏览器事件。
// 输出：可用 node --test 重跑的断言；不发起外网请求。
import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import { attach, browser, entry, Event } from './sniffer-test-support.mjs';

const response = (url, type) => ({ url, headers: { get: () => type } });

test('子框架不安装；顶层只经挑战握手发送媒体且无公开回调', async () => {
  assert.deepEqual((await browser('https://example.test/', { nested: true })).messages, []);
  const b = await browser('https://example.test/');
  assert.deepEqual(b.messages.map((m) => [m.v, m.kind]), [[2, 'hello']]);
  assert.equal(b.window.installSniffer, undefined);
  assert.equal(b.window.token, undefined);
});

test('泛用 DOM/fetch/XHR/Performance 观察透明、有界且去重', async () => {
  const original = Promise.resolve(response('https://cdn.test/no-ext', 'video/mp4; codecs=avc1'));
  const b = await browser('https://example.test/', { fetch: () => original });
  // 页面重写桥、JSON.stringify 与继承的 toJSON 不影响已捕获的通道。
  b.window.chrome.webview.postMessage = () => assert.fail('late message hook');
  vm.runInContext('JSON.stringify = () => { throw Error("late stringify hook") }; Object.prototype.toJSON = () => { throw Error("late toJSON hook") }', b.context);
  assert.equal(b.window.fetch('/track'), original);
  await original;
  const x = new b.xhr();
  x.open('GET', '/track');
  x.responseURL = 'https://assets.test/x.wav';
  x.dispatch('load', new Event(x));
  b.drain();
  assert.equal(b.items().some((i) => i.name === 'x.wav'), false);
  x.dispatch('load', new Event(x, true));
  attach(b.root, 'img', { src: '/cover.webp' });
  attach(b.root, 'img', { src: 'data:image/png;base64,x' });
  b.resources(entry('https://example.test/cover.webp#fragment'), entry('https://u:p@assets.test/s.mp3'));
  b.drain();
  assert.deepEqual(b.items().map((it) => it.name).sort(), ['cover.webp', 'no-ext.mp4', 'x.wav']);
  b.resources(...Array.from({ length: 260 }, (_, i) => entry(`https://cdn.test/${i}.jpg`)));
  b.drain();
  assert.equal(b.items().length, 200);
  assert.ok(b.messages.every((m) => !m.items || m.items.length <= 16));
});

test('SPA 切换先清空，丢弃旧响应和资源，并继续观察新路由', async () => {
  let settle;
  const original = new Promise((r) => { settle = r; });
  const b = await browser('https://example.test/a', { fetch: () => original });
  b.window.fetch('/old');
  b.tick();
  b.window.history.pushState(null, '', '/b');
  settle(response('https://cdn.test/old.mp3', 'audio/mpeg'));
  await original;
  b.resources(entry('https://cdn.test/old.png'), entry('https://cdn.test/new.jpg', 200));
  b.drain();
  await b.ready();
  b.drain();
  assert.deepEqual(b.items().map((it) => it.name), ['new.jpg']);
});
