// 职责：提供 Pixabay 生产脚本使用的最小 DOM 子集，不执行或加载页面内资源。
// 输入：受控 HTML 样本、文档 URL 和脚本发出的 CSS 查询。
// 输出：按文档顺序查询的树、可见性与可惰性解析的 template 片段。
import assert from 'node:assert/strict';

const entities = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0' };
const decode = (text) => text.replace(/&(#x[\da-f]+|#\d+|[a-z]+);/gi, (literal, name) => {
  if (name.startsWith('#')) {
    return String.fromCodePoint(name[1].toLowerCase() === 'x' ? parseInt(name.slice(2), 16) : Number(name.slice(1)));
  }
  return Object.hasOwn(entities, name) ? entities[name] : literal;
});

const selectors = new Map();
function compile(selector) {
  if (selectors.has(selector)) return selectors.get(selector);
  const result = selector.split(',').map((group) => {
    // Only descendant combinators, tags, class names and attribute operators used by these scripts.
    const chain = group.trim().match(/(?:\[[^\]]*\]|[^\s\[])+/g);
    assert.ok(chain?.length, `Unsupported fixture selector: ${selector}`);
    return chain.map((compound) => {
      const tag = compound.match(/^[\w-]+/)?.[0];
      const filters = tag ? [(node) => node.localName === tag.toLowerCase()] : [];
      let rest = compound.slice(tag?.length ?? 0);
      while (rest) {
        const cls = rest.match(/^\.([\w-]+)/);
        if (cls) {
          filters.push((node) => (node.getAttribute('class') ?? '').split(/\s+/).includes(cls[1]));
          rest = rest.slice(cls[0].length);
          continue;
        }
        const attr = rest.match(/^\[([\w-]+)(?:([*~$^]?=)"([^"]*)"(?:\s+(i))?)?\]/);
        assert.ok(attr, `Unsupported fixture selector: ${selector}`);
        const [, name, operator, operand, insensitive] = attr;
        filters.push((node) => {
          const value = node.getAttribute(name);
          if (value === null) return false;
          if (!operator) return true;
          const actual = insensitive ? value.toLowerCase() : value;
          const expected = insensitive ? operand.toLowerCase() : operand;
          if (operator === '=') return actual === expected;
          if (operator === '*=') return actual.includes(expected);
          if (operator === '^=') return actual.startsWith(expected);
          if (operator === '$=') return actual.endsWith(expected);
          return actual.split(/\s+/).includes(expected);
        });
        rest = rest.slice(attr[0].length);
      }
      return (element) => filters.every((test) => test(element));
    });
  });
  selectors.set(selector, result);
  return result;
}

function matches(element, groups) {
  return groups.some((chain) => {
    if (!chain.at(-1)(element)) return false;
    let node = element;
    for (let i = chain.length - 2; i >= 0; i--) {
      do { node = node.parentElement; } while (node && !chain[i](node));
      if (!node) return false;
    }
    return true;
  });
}

const getText = (node) => typeof node === 'string' ? node : node.textContent;
class Tree {
  children = [];
  parentElement = null;

  get textContent() { return this.children.map(getText).join(''); }

  querySelectorAll(selector) {
    const groups = compile(selector);
    const found = [];
    function visit(node) {
      for (const child of node.children) {
        if (typeof child === 'string') continue;
        if (matches(child, groups)) found.push(child);
        visit(child);
      }
    }
    visit(this);
    return found;
  }

  querySelector(selector) { return this.querySelectorAll(selector)[0] ?? null; }
}

const styleValue = (node, property) => node.getAttribute('style')?.split(';')
  .map((rule) => rule.trim().split(/\s*:\s*/)).find(([key]) => key === property)?.[1];

export function getComputedStyle(element) {
  let visibility;
  for (let node = element; node && !visibility; node = node.parentElement) {
    visibility = styleValue(node, 'visibility');
  }
  return { visibility: visibility ?? 'visible', position: styleValue(element, 'position') ?? 'static' };
}

class Element extends Tree {
  clicks = 0;

  constructor(localName, attributes, page) {
    super();
    this.localName = localName;
    this.attributes = attributes;
    this.page = page;
    if (localName === 'template') this.content = new Tree();
  }

  set innerHTML(html) {
    assert.equal(this.localName, 'template', 'Only inert template parsing is allowed');
    this.content = new Tree();
    parse(html, this.content, this.page);
  }

  getAttribute(name) { return this.attributes.get(name.toLowerCase()) ?? null; }
  hasAttribute(name) { return this.attributes.has(name.toLowerCase()); }
  get href() { return this.hasAttribute('href') ? new URL(this.getAttribute('href'), this.page).href : ''; }
  get disabled() { return this.hasAttribute('disabled'); }
  get form() { return this.closest('form'); }
  get type() { return this.getAttribute('type') ?? 'submit'; }
  get innerText() { return this.textContent; }
  click() { this.clicks++; }

  getClientRects() {
    for (let node = this; node; node = node.parentElement) {
      if (node.hasAttribute('hidden') || styleValue(node, 'display') === 'none') return [];
    }
    return [{}];
  }

  matches(selector) { return matches(this, compile(selector)); }

  closest(selector) {
    const groups = compile(selector);
    for (let node = this; node; node = node.parentElement) {
      if (matches(node, groups)) return node;
    }
    return null;
  }

  contains(element) {
    for (let node = element; node; node = node.parentElement) {
      if (node === this) return true;
    }
    return false;
  }
}

const voidTags = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
function parse(html, tree, page) {
  // Strictly parse fixture markup only; no layout, resource loading or document repair.
  const token = /<!--[^]*?-->|<!doctype html>|<script\b(?:[^'">]|"[^"]*"|'[^']*')*>[^]*?<\/script\s*>|<\/?[a-z][\w-]*(?:[^'"<>]|"[^"]*"|'[^']*')*>|[^<]+/giy;
  const attribute = /\s*([\w:-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s]+)))?/gy;
  const stack = [tree];
  let cursor = 0;
  while (cursor < html.length) {
    token.lastIndex = cursor;
    const match = token.exec(html);
    assert.ok(match, `Invalid fixture HTML at ${cursor}`);
    const raw = match[0];
    cursor = token.lastIndex;
    if (raw.startsWith('<!')) continue;
    const parent = stack.at(-1);
    const target = parent.content ?? parent;
    if (!raw.startsWith('<')) {
      target.children.push(decode(raw));
      continue;
    }
    const [, closing, name, attrs, scriptText] = raw.match(/^<(\/?)([\w-]+)((?:[^'">]|"[^"]*"|'[^']*')*)>([^]*)$/);
    const tag = name.toLowerCase();
    if (closing) {
      assert.equal(stack.pop().localName, tag, `Unbalanced fixture HTML: ${raw}`);
      continue;
    }
    const attributes = new Map();
    attribute.lastIndex = 0;
    let next;
    while ((next = attribute.exec(attrs))) {
      attributes.set(next[1].toLowerCase(), decode(next[2] ?? next[3] ?? next[4] ?? ''));
    }
    const element = new Element(tag, attributes, page);
    element.parentElement = target instanceof Element ? target : null;
    target.children.push(element);
    if (tag === 'script') element.children.push(scriptText.replace(/<\/script\s*>$/i, ''));
    else if (!voidTags.has(tag)) stack.push(element);
  }
  assert.equal(stack.length, 1, 'Unclosed element in fixture HTML');
}

export function documentFor(html, page) {
  const document = new Tree();
  document.templates = [];
  document.createElement = (tag) => {
    assert.equal(tag, 'template', 'Fixture only supports creating inert templates');
    const template = new Element(tag, new Map(), page);
    document.templates.push(template);
    return template;
  };
  parse(html, document, page);
  document.body = document.querySelector('body');
  return document;
}
