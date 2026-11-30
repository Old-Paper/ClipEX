// 职责：在受控 Node VM 中装载并运行未改写的生产脚本。
// 输入：测试文档、同源回环 HTTP 和生产脚本路径。
// 输出：可检查的真实 HTTP 请求、模板活动及脚本返回值。
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setImmediate, setTimeout as sleep } from 'node:timers/promises';
import { createContext, Script } from 'node:vm';
import { documentFor, getComputedStyle } from './pixabay_fixture_dom.mjs';

const scripts = Object.fromEntries(['tags', 'detail', 'control'].map((name) => {
  const suffix = name === 'control' ? '' : `_${name}`;
  const filename = `webview_pixabay${suffix}.js`;
  const source = readFileSync(new URL(`../../src/portal/${filename}`, import.meta.url), 'utf8');
  return [name, new Script(source, { filename })];
}));

export function runtime(html, page) {
  const document = documentFor(html, page);
  const location = new URL(page);
  assert.equal(location.hostname, '127.0.0.1');
  const calls = [];
  const timers = [];
  const window = {};
  window.top = window;
  const fetch = async (url, options) => {
    const { promise: finished, resolve: done } = Promise.withResolvers();
    calls.push({ url, options, finished });
    try {
      // Fail closed even if a regression attempts cross-origin I/O or redirect following.
      assert.equal(new URL(url).origin, location.origin);
      assert.equal(options.redirect, 'error');
      const response = await globalThis.fetch(url, options);
      const body = response.body;
      if (!body) done();
      const cancel = async (stream) => {
        try { await stream.cancel(); } finally { done(); }
      };
      return {
        ok: response.ok, url: response.url, headers: response.headers,
        body: body && {
          cancel: () => cancel(body),
          getReader() {
            const reader = body.getReader();
            return {
              cancel: () => cancel(reader),
              async read() {
                try {
                  const chunk = await reader.read();
                  if (chunk.done) done();
                  return chunk;
                } catch (error) {
                  done();
                  throw error;
                }
              },
            };
          },
        },
      };
    } catch (error) {
      done();
      throw error;
    }
  };
  const context = createContext({ document, window, location, getComputedStyle, fetch, URL, AbortSignal,
    TextDecoder, btoa, setTimeout: (callback, delay) => timers.push({ callback, delay }) });
  const code = Object.fromEntries(Object.entries(scripts).map(([key, script]) => [key, script.runInContext(context)]));
  // Move snapshots across VM realms by the same JSON boundary used by native ExecuteScript.
  const snapshot = (value) => JSON.parse(JSON.stringify(value));
  return {
    document, location, window, calls, timers,
    scan: (id) => snapshot(code.tags(document, page, id)),
    control: (args) => snapshot(code.control({ page, ...args }, code.tags)),
    detail: (args) => snapshot(code.detail({ page, ...args }, code.tags)),
    async complete(index, expectedUrl) {
      assert.equal(calls.length, index + 1, 'Production script must make exactly one fetch per accepted action');
      const { url, options, finished } = calls[index];
      assert.equal(url, expectedUrl);
      for (const [name, expected] of Object.entries({ method: 'GET', mode: 'same-origin',
        credentials: 'same-origin', redirect: 'error', cache: 'no-store' })) {
        assert.equal(options[name], expected, `fetch option ${name}`);
      }
      assert.ok(options.signal instanceof AbortSignal);
      const deadline = new AbortController();
      try {
        await Promise.race([finished, sleep(6000, undefined, { signal: deadline.signal }).then(() => {
          throw new Error(`Unfinished fixture HTTP request: ${url}`);
        })]);
      } finally {
        deadline.abort();
      }
      // EOF/cancel was observed inside fetch/reader; let the script consume it before checking window keys.
      await setImmediate();
      assert.equal(calls.length, index + 1);
    },
  };
}
