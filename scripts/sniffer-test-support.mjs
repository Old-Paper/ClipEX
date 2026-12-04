// 职责：以 Rust 生产 include 顺序执行素材网探针和 v2 消息桥。
// 输入：源码、合成 URL、时钟、DOM 和 mock 原生消息。
// 输出：可重复的离线观测及保存请求；不联网、不替代真实 Runtime 验收。
import assert from 'node:assert/strict';
import { generateKeyPairSync, sign, webcrypto } from 'node:crypto';
import fs from 'node:fs/promises';
import vm from 'node:vm';
import { attach, descendants, dispatch, shadows, Element, Event, EventTarget } from './sniffer-shadow-fixture.mjs';

const source = await fs.readFile(new URL('../src-tauri/src/portal/sniffer/probe_script.rs', import.meta.url), 'utf8');
const files = [...source.matchAll(/include_str!\("\.\.\/\.\.\/\.\.\/\.\.\/(src\/browser\/sniffer\/[^\"]+\.js)"\)/g)].map((m) => m[1]);
const scripts = await Promise.all(files.map((f) => fs.readFile(new URL(`../${f}`, import.meta.url), 'utf8')));
const raw = (name) => source.match(new RegExp(`const ${name}: &str = r#"([\\s\\S]*?)"#;`))?.[1];
assert.ok(scripts.length && raw('WIRE') && raw('INSTALL'), 'fixture must reuse complete Rust assembly');
const token = 'mock-private-token-128';
const { publicKey, privateKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
const jwk = publicKey.export({ format: 'jwk' });
const receiptPublic = Buffer.concat([Buffer.from([4]), Buffer.from(jwk.x, 'base64url'), Buffer.from(jwk.y, 'base64url')]).toString('base64');
const install = `(() => { 'use strict'; const tab = 'mock-tab', token = ${JSON.stringify(token)}, receiptPublic = ${JSON.stringify(receiptPublic)};\n${raw('WIRE')}\n${scripts.join('\n')}\n${raw('INSTALL')}\n})();`;

async function browser(href, { nested = false, fetch, auto = true, allow = true } = {}) {
  const root = new Element('html');
  const messages = [];
  const timers = new Map();
  let serial = 0;
  const window = new EventTarget();
  const channel = new EventTarget();
  const xhr = class extends EventTarget {
    open() {}
    getResponseHeader() { return this.type; }
  };
  class HTMLAudioElement extends Element {
    constructor(src) { super('audio'); this.src = src; }
    play() { return this.result || Promise.resolve(); }
  }
  function Audio(src) { return new HTMLAudioElement(src); }
  Audio.prototype = HTMLAudioElement.prototype;
  let mutation, resources;
  let now = 1;
  channel.postMessage = (value) => {
    assert.equal(typeof value, 'string');
    assert.ok(value.startsWith(token + '\n'));
    messages.push(JSON.parse(value.slice(token.length + 1)));
  };
  const tab_id = 'mock-tab';
  let seq = 0, active;
  function track(promise) { active = promise; return promise; }
  const subtle = {
    importKey: (...args) => track(webcrypto.subtle.importKey(...args)),
    verify: (...args) => track(webcrypto.subtle.verify(...args)),
  };
  const crypto = { subtle, randomUUID: webcrypto.randomUUID.bind(webcrypto) };
  async function settled() {
    let prev;
    do { prev = active; await prev; } while (active !== prev);
  }
  const packet = (payload) => {
    const body = JSON.stringify({ channel: 'clipex-host-receipt-v1', seq: ++seq, payload });
    const signature = sign('sha256', Buffer.from(body), { key: privateKey, dsaEncoding: 'ieee-p1363' });
    return signature.toString('base64') + body;
  };
  async function deliver(data) {
    channel.dispatch('message', new Event(channel, false, data));
    await settled();
  }
  const incoming = (data, signed = true) => deliver(signed ? packet(data) : data);
  let nav = 0;
  let epoch;
  async function ready(quick_enabled = allow) {
    const nav_nonce = `mock-nav-${++nav}`;
    await incoming({ v: 2, tab_id, kind: 'challenge', nav_nonce, page: window.location.href });
    const hello = messages.at(-1);
    assert.equal(hello.kind, 'hello');
    epoch = `mock-epoch-${nav}`;
    await incoming({ v: 2, tab_id, kind: 'ready', doc_id: hello.doc_id, nav_nonce, epoch, quick_enabled });
  }
  Object.assign(window, {
    document: {
      documentElement: root,
      get baseURI() { return window.location.href; },
      createElement: (tag) => new Element(tag),
      querySelector: (selector) => root.querySelector(selector),
      querySelectorAll: (selector) => root.querySelectorAll(selector),
      createTreeWalker: (node) => {
        const iter = descendants(node);
        return { nextNode: () => iter.next().value };
      },
    },
    chrome: { webview: channel }, crypto, atob,
    location: new URL(href), innerWidth: 800, innerHeight: 600,
    history: Object.fromEntries(['pushState', 'replaceState'].map((verb) => [verb,
      (_data, _unused, path) => { window.location = new URL(path, window.location); }])),
    performance: { now: () => now },
    setTimeout: (fn, delay = 0) => {
      timers.set(++serial, { fn, at: now + delay, delay });
      return serial;
    },
    clearTimeout: (id) => timers.delete(id),
    requestAnimationFrame: (fn) => window.setTimeout(fn, 16),
    URL, Element, Event, EventTarget, TextDecoder, TextEncoder, XMLHttpRequest: xhr, fetch, Audio, HTMLAudioElement,
    MutationObserver: class { constructor(fn) { mutation = fn; } observe() {} },
    PerformanceObserver: class { constructor(fn) { resources = fn; } observe() {} },
  });
  window.self = window.window = window;
  window.top = nested ? {} : window;
  const context = vm.createContext(window);
  vm.runInContext(install, context);
  if (auto && !nested) await ready();
  return {
    window, context, root, messages, xhr, ready, incoming, packet, deliver,
    quicks: () => messages.filter((m) => m.kind === 'quick'),
    items: () => messages.filter((m) => m.kind === 'media').flatMap((m) => m.items),
    primary: () => messages.findLast((m) => m.kind === 'primary')?.primary_key,
    async feedback(request, state, message, signed = true, asset_id = ['saved', 'duplicate'].includes(state) ? 'offline-asset-id' : null) {
      await incoming({ v: 2, tab_id, kind: 'job', status: { tab_id, epoch: request.epoch, request_id: request.request_id, state, message, asset_id } }, signed);
    },
    tick(ms = 100) { now += ms; },
    drain() {
      for (let i = 0; ; i++) {
        const readyTimer = Array.from(timers).find(([, timer]) => timer.delay < 150 || timer.at <= now);
        if (!readyTimer) break;
        assert.ok(i < 500, 'scan and flush must settle');
        const [id, { fn }] = readyTimer;
        timers.delete(id);
        fn();
      }
    },
    watchdogs: () => Array.from(timers.values()).filter((timer) => timer.delay >= 2000).length,
    mutate(changes) { mutation(changes); },
    resources(...entries) { resources({ getEntries: () => entries }); },
  };
}
const entry = (name, startTime = 1) => ({ name, startTime });
export { attach, browser, dispatch, entry, Event, shadows };
