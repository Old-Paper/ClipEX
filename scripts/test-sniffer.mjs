// 职责：离线验证隔离素材网探针、候选排序和一键保存边界。
// 输入：原生注入顺序下的三个纯 JS 源文件及合成浏览器事件。
// 输出：可用 node --test 重跑的断言；不发起外网请求。
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import test from 'node:test';
import vm from 'node:vm';

const files = ['snifferScript.js', 'pinterestParser.js', 'myinstantsAdapter.js'];
const scripts = await Promise.all(files.map((f) => fs.readFile(new URL(`../src/browser/sniffer/${f}`, import.meta.url), 'utf8')));
const token = 'mock-private-token-128';
const install = `(() => { const token = ${JSON.stringify(token)}; ${scripts.join('\n')}\n installSniffer(token); })()`;

class Event {
  constructor(target, isTrusted = false, detail) {
    this.isTrusted = isTrusted;
    this.detail = detail;
    this.node = target;
  }
  get target() { return this.node; }
  preventDefault() { this.prevented = true; }
  stopImmediatePropagation() { this.stopped = true; }
}
class EventTarget {
  listeners = new Map();
  addEventListener(name, cb) {
    if (!this.listeners.has(name)) this.listeners.set(name, new Set());
    this.listeners.get(name).add(cb);
  }
  removeEventListener(name, cb) { this.listeners.get(name)?.delete(cb); }
  dispatch(name, event) {
    for (const cb of this.listeners.get(name) || []) cb(event);
  }
}
class Element {
  nodeType = 1;
  isConnected = true;
  children = [];
  style = {};
  constructor(tag, attrs = {}) {
    this.tagName = tag.toUpperCase();
    this.attrs = attrs;
    this.id = attrs.id;
    this.className = attrs.class || '';
  }
  getAttribute(key) { return this.attrs[key] ?? null; }
  hasAttribute(key) { return this.getAttribute(key) !== null; }
  setAttribute(key, value) { this.attrs[key] = value; }
  appendChild(node) { node.parentElement = this; this.children.push(node); return node; }
  remove() { this.isConnected = false; this.parentElement.children = this.parentElement.children.filter((node) => node !== this); }
  matches(selectors) {
    return selectors.split(', ').some((selector) => {
      const [, tag, attr] = /^(\w+)?(?:\[([\w-]+)\])?$/.exec(selector) || [];
      if (tag || attr) return (!tag || tag.toUpperCase() === this.tagName) && (!attr || this.hasAttribute(attr));
      if (selector.startsWith('.')) return this.className.split(' ').includes(selector.slice(1));
      if (selector.startsWith('#')) return this.id === selector.slice(1);
      return false;
    });
  }
  closest(selector) { return this.matches(selector) ? this : this.parentElement?.closest(selector); }
  querySelector(selector) { return [...descendants(this)].find((node) => node.matches(selector)); }
}
function* descendants(node) {
  for (const child of node.children) {
    yield child;
    yield* descendants(child);
  }
}

function browser(href, { nested = false, fetch } = {}) {
  const root = new Element('html');
  const messages = [];
  const timers = [];
  const window = new EventTarget();
  const xhr = class extends EventTarget {
    open() {}
    getResponseHeader() { return this.type; }
  };
  let mutation, resources;
  let now = 1;
  Object.assign(window, {
    document: {
      documentElement: root,
      get baseURI() { return window.location.href; },
      createElement: (tag) => new Element(tag),
      querySelector: (selector) => root.querySelector(selector),
      createTreeWalker: (node) => {
        const iter = descendants(node);
        return { nextNode: () => iter.next().value };
      },
    },
    chrome: { webview: { postMessage(value) {
      assert.equal(typeof value, 'string');
      assert.ok(value.startsWith(token + '\n'));
      messages.push(JSON.parse(value.slice(token.length + 1)));
    } } },
    location: new URL(href),
    history: Object.fromEntries(['pushState', 'replaceState'].map((verb) => [verb,
      (_data, _unused, path) => { window.location = new URL(path, window.location); } ])),
    performance: { now: () => now },
    setTimeout: (fn) => timers.push(fn),
    URL, Element, Event, EventTarget, TextDecoder, XMLHttpRequest: xhr, fetch,
    MutationObserver: class { constructor(fn) { mutation = fn; } observe() {} },
    PerformanceObserver: class { constructor(fn) { resources = fn; } observe() {} },
  });
  window.window = window;
  window.top = nested ? {} : window;
  const context = vm.createContext(window);
  vm.runInContext(install, context);
  return {
    window, context, root, messages, xhr,
    items: () => messages.filter((m) => m.kind === 'media').flatMap((m) => m.items),
    tick() { now += 100; },
    drain() {
      for (let i = 0; timers.length; i++) {
        assert.ok(i < 500, 'scan and flush must settle');
        timers.shift()();
      }
    },
    mutate(changes) { mutation(changes); },
    resources(...entries) { resources({ getEntries: () => entries }); },
  };
}
const entry = (name, startTime = 1) => ({ name, startTime });
const attach = (parent, tag, attrs) => parent.appendChild(new Element(tag, attrs));
const response = (url, type) => ({ url, headers: { get: () => type } });
const pinHash = '1234567890abcdef1234567890abcdef';
const pinCdn = 'https://i.pinimg.com';
const pinImg = (size, ext = 'jpg', hash = pinHash) => `${pinCdn}/${size}/12/34/56/${hash}.${ext}`;

test('子框架不安装；顶层开启时立即发送空批次且无公开回调', () => {
  assert.deepEqual(browser('https://example.test/', { nested: true }).messages, []);
  const b = browser('https://example.test/');
  assert.deepEqual(b.messages, [{ page: 'https://example.test/', kind: 'media', items: [] }]);
  assert.equal(b.window.installSniffer, undefined);
  assert.equal(b.window.token, undefined);
});

test('泛用 DOM/fetch/XHR/Performance 观察透明、有界且去重', async () => {
  const original = Promise.resolve(response('https://cdn.test/no-ext', 'video/mp4; codecs=avc1'));
  const b = browser('https://example.test/', { fetch: () => original });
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
  assert.ok(b.messages.every((m) => m.items.length <= 16));
});

test('SPA 切换先清空，丢弃旧响应和资源，并继续观察新路由', async () => {
  let settle;
  const original = new Promise((r) => { settle = r; });
  const b = browser('https://example.test/a', { fetch: () => original });
  b.window.fetch('/old');
  b.tick();
  b.window.history.pushState(null, '', '/b');
  settle(response('https://cdn.test/old.mp3', 'audio/mpeg'));
  await original;
  b.resources(entry('https://cdn.test/old.png'), entry('https://cdn.test/new.jpg', 200));
  b.drain();
  assert.deepEqual(b.messages.map((m) => [m.page, m.items.map((it) => it.name)]), [
    ['https://example.test/a', []], ['https://example.test/b', []], ['https://example.test/b', ['new.jpg']],
  ]);
});

test('Pinterest 合并 srcset/内联原图，保留实际后缀、高分辨率 MP4 及 HLS', () => {
  const b = browser('https://www.pinterest.com/pin/30/');
  attach(b.root, 'img', { src: pinImg('236x'), srcset: `${pinImg('236x')} 236w, ${pinImg('736x')} 736w` });
  const tiny = 'abcdefabcdefabcdefabcdefabcdefab';
  const avatar = attach(b.root, 'img', { src: pinImg('originals', 'jpg', tiny), alt: 'avatar' });
  b.resources(entry(pinImg('75x75_RS', 'jpg', tiny)));
  const inline = attach(b.root, 'script', { id: '__PWS_DATA__' });
  inline.textContent = `window.__PWS_DATA__ = ${JSON.stringify({ pin: {
    images: { orig: { url: pinImg('originals', 'png') }, '236x': { url: pinImg('236x') } },
    videos: { video_list: {
      V_480: { url: `https://v1.pinimg.com/videos/${pinHash}_small.mp4`, height: 480 },
      V_1080: { url: `https://v1.pinimg.com/videos/${pinHash}.mp4`, height: 1080 },
      HLS: { url: `https://v1.pinimg.com/videos/${pinHash}.m3u8` },
    } },
  } })};`;
  b.drain();
  const found = b.items();
  assert.equal(found.length, 2);
  const [img, video] = found;
  assert.equal(img.name, `${pinHash}.png`);
  assert.equal(img.candidates[0], pinImg('originals', 'png'));
  assert.ok(img.candidates.includes(pinImg('736x')));
  assert.equal(img.preview, pinImg('236x'));
  assert.match(video.candidates[0], /abcdef\.mp4$/);
  assert.match(video.candidates.at(-1), /\.m3u8$/);
  assert.deepEqual(b.root.children.map((node) => node.tagName), ['IMG', 'IMG', 'SCRIPT']);
  assert.equal(avatar.getAttribute('src'), pinImg('originals', 'jpg', tiny));
});

test('Pinterest JSON fetch 无长度也能解析，不读取原始支流', async () => {
  const url = 'https://www.pinterest.com/resource/PinResource/get/';
  const original = new Response(JSON.stringify({ data: { images: { orig: { url: pinImg('originals', 'webp') } } } }),
    { headers: { 'content-type': 'application/json' } });
  Object.defineProperty(original, 'url', { value: url });
  const b = browser('https://www.pinterest.com/pin/30/', { fetch: () => Promise.resolve(original) });
  assert.equal(await b.window.fetch(url), original);
  assert.match(await original.text(), /originals/);
  await new Promise(setImmediate);
  b.drain();
  assert.equal(b.items()[0]?.candidates[0], pinImg('originals', 'webp'));
});

test('MyInstants 动态卡片、同源限定、真实按钮与状态回执', () => {
  const b = browser('https://www.myinstants.com/en/index/');
  const card = attach(b.root, 'div', { class: 'instant' });
  attach(card, 'button', { onclick: `play('/media/sounds/chime.mp3', 'chime')` });
  attach(card, 'a', { class: 'instant-link', href: '/instant/chime/' }).textContent = '../Chime: Bell?';
  const original = attach(card, 'a', { href: '/media/sounds/chime.mp3', download: '' });
  const icon = attach(original, 'span');
  const fake = attach(card, 'button', { class: 'clipex-save-sound' });
  b.drain();
  const button = card.children.at(-1);
  assert.notEqual(button, fake);
  assert.equal(b.items().find((i) => i.name === '_Chime_ Bell_.mp3')?.label, '../Chime: Bell?');
  const bad = attach(b.root, 'div', { class: 'instant' });
  attach(bad, 'button', { onclick: `play('https://myinstants.com/media/sounds/cross.mp3')` });
  const second = attach(b.root, 'div', { class: 'instant-card' });
  attach(second, 'audio', { src: '/media/sounds/beep.mp3' });
  b.mutate([{ type: 'childList', target: b.root, addedNodes: [bad, second] }]);
  b.drain();
  assert.equal(bad.children.length, 1);
  assert.equal(second.children.at(-1).className, 'clipex-save-sound');
  b.window.dispatch('click', new Event(button));
  b.window.dispatch('click', new Event(fake, true));
  assert.ok(b.messages.every((m) => m.kind !== 'quick'));
  const click = new Event(button, true);
  b.window.dispatch('click', click);
  assert.ok(click.prevented && click.stopped);
  assert.equal(button.textContent, '下载中…');
  const quick = b.messages.at(-1);
  assert.equal(quick.kind, 'quick');
  assert.match(quick.id, /^[\w-]{1,64}$/);
  assert.deepEqual(quick.items[0].candidates, ['https://www.myinstants.com/media/sounds/chime.mp3']);
  b.window.dispatch('click', new Event(button, true));
  assert.equal(b.messages.at(-1), quick);
  b.window.dispatch('clipex:sniffer-status', { detail: { id: quick.id, state: 'failed' } });
  assert.equal(button.disabled, false);
  b.window.dispatch('click', new Event(button, true));
  const retry = b.messages.at(-1);
  assert.notEqual(retry.id, quick.id);
  b.window.dispatch('clipex:sniffer-status', { detail: { id: retry.id, state: 'saved' } });
  assert.equal(button.textContent, '已保存');
  const direct = attach(second, 'a', { href: '/media/sounds/beep.mp3' });
  b.mutate([{ type: 'childList', target: second, addedNodes: [direct] }]);
  b.drain();
  const directClick = new Event(direct, true);
  b.window.dispatch('click', directClick);
  assert.ok(directClick.prevented && directClick.stopped);
  assert.equal(b.messages.at(-1).kind, 'quick');
  assert.equal(b.messages.at(-1).items[0].name, 'beep.mp3');
  const repeat = new Event(icon, true);
  b.window.dispatch('click', repeat);
  assert.ok(repeat.prevented && repeat.stopped);
  b.window.history.replaceState(null, '', '/en/instant/new/');
  b.window.dispatch('click', new Event(second.children.at(-1), true));
  assert.equal(b.messages.at(-1).kind, 'media');
});
