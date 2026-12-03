// 职责：为探针测试提供最小 DOM、闭合 Shadow 和事件捕获夹具。
// 输入：合成节点、选择器、指针和点击事件。
// 输出：离线事件/布局替身；不等同于 WebView2 真实输入。
class Event {
  constructor(target, isTrusted = false, data) { Object.assign(this, { target, isTrusted, data }); }
  composedPath() { return [this.target]; }
  preventDefault() { this.prevented = true; }
  stopImmediatePropagation() { this.stopped = true; }
}
class EventTarget {
  listeners = new Map();
  addEventListener(name, cb, capture = false) {
    if (!this.listeners.has(name)) this.listeners.set(name, new Map());
    this.listeners.get(name).set(cb, capture);
  }
  removeEventListener(name, cb) { this.listeners.get(name)?.delete(cb); }
  dispatch(name, event) {
    const listeners = this.listeners.get(name) || [];
    for (const phase of [true, false]) {
      for (const [cb, capture] of listeners) {
        if (capture !== phase) continue;
        cb(event);
        if (event.stopped) return;
      }
    }
  }
}
class Element extends EventTarget {
  nodeType = 1;
  children = [];
  style = {};
  constructor(tag, attrs = {}) {
    super();
    this.tagName = tag.toUpperCase();
    this.attrs = attrs;
  }
  get id() { return this.attrs.id; }
  get className() { return this.attrs.class || ''; }
  get isConnected() { return this.tagName === 'HTML' || Boolean((this.parentElement || this.host)?.isConnected); }
  getAttribute(key) { return this.attrs[key] ?? null; }
  hasAttribute(key) { return this.getAttribute(key) !== null; }
  setAttribute(key, value) { this.attrs[key] = value; }
  append(...nodes) { for (const node of nodes) this.appendChild(node); }
  appendChild(node) {
    if (node.parentElement) node.remove();
    node.parentElement = this;
    this.children.push(node);
    return node;
  }
  remove() {
    if (!this.parentElement) return;
    this.parentElement.children = this.parentElement.children.filter((node) => node !== this);
    this.parentElement = null;
  }
  matches(selectors) {
    return selectors.split(/,\s*/).some((selector) => {
      if (selector.startsWith('.')) return this.className.split(' ').includes(selector.slice(1));
      if (selector.startsWith('#')) return this.id === selector.slice(1);
      const at = selector.indexOf(' ');
      if (at >= 0 && (selector.indexOf('[') < 0 || at < selector.indexOf('['))) {
        return this.matches(selector.slice(at + 1)) && this.parentElement?.closest(selector.slice(0, at));
      }
      const tag = /^\w+/.exec(selector)?.[0];
      if (tag && tag.toUpperCase() !== this.tagName) return false;
      const attrs = [...selector.matchAll(/\[([\w-]+)(?:(\^=|\*=|=)"([^"]*)"( i)?)?\]/g)];
      return Boolean(tag || attrs.length) && attrs.every(([, key, op, value, insensitive]) => {
        let raw = this.getAttribute(key);
        if (raw === null) return false;
        if (insensitive) raw = raw.toLowerCase();
        return op === '^=' ? raw.startsWith(value) : op === '*=' ? raw.includes(value) : op === '=' ? raw === value : true;
      });
    });
  }
  closest(selector) { return this.matches(selector) ? this : this.parentElement?.closest(selector); }
  querySelectorAll(selector) { return [...descendants(this)].filter((node) => node.matches(selector)); }
  querySelector(selector) { return this.querySelectorAll(selector)[0]; }
  contains(node) { return this === node || [...descendants(this)].includes(node); }
  attachShadow({ mode }) {
    const root = new Element('shadow');
    root.host = this;
    this.testShadow = root;
    this.shadowRoot = mode === 'open' ? root : null;
    return root;
  }
  getBoundingClientRect() { return this.rect || { left: 10, right: 210, top: 10, bottom: 210, width: 200, height: 200 }; }
}
function* descendants(node) {
  for (const child of node.children) {
    yield child;
    yield* descendants(child);
  }
}
const attach = (parent, tag, attrs) => parent.appendChild(new Element(tag, attrs));
const shadows = (parent) => [...descendants(parent)].filter((node) => node.testShadow);
function dispatch(b, name, target, trusted = true) {
  const event = new Event(target, trusted);
  let node = target;
  while (node.parentElement) node = node.parentElement;
  if (node.host) node.dispatch(name, event);
  else b.window.dispatch(name, event);
  return event;
}
export { attach, descendants, dispatch, shadows, Element, Event, EventTarget };
