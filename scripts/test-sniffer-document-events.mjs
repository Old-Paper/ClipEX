// 职责：复现嗅探事件退订竞态，并验证主文档订阅与逐标签同步解绑。
// 输入：实际 Tauri JS API、模拟原生事件队列、合成快照与回执。
// 输出：离线 Node 测试结果；不读真实资料、不启动 WebView2、不发网络请求。
import assert from "node:assert/strict";
import test from "node:test";
import { listen } from "@tauri-apps/api/event";
import { documentTabEvent } from "../src/browser/sniffer/documentEvent.ts";
import { sniffer, watchSnifferPage } from "../src/browser/sniffer/ipc.ts";

function bridge(t) {
  const original = Object.getOwnPropertyDescriptor(globalThis, "window");
  const callbacks = new Map(), listeners = new Map(), pending = [], sent = [], missing = [];
  let nextId = 0;
  function transformCallback(handler) {
    callbacks.set(++nextId, handler);
    return nextId;
  }
  Object.defineProperty(globalThis, "window", { configurable: true, value: {
    __TAURI_INTERNALS__: {
      transformCallback,
      invoke(command, args) {
        sent.push(command);
        return new Promise((resolve, reject) => pending.push({ command, args, resolve, reject }));
      },
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: {
      unregisterListener(event, id) { callbacks.delete(listeners.get(event).get(id)); },
    },
  } });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "window", original);
    else delete globalThis.window;
  });
  function take(command) {
    const request = pending.shift();
    assert.equal(request?.command, command);
    return request;
  }
  function acceptListen(event) {
    const { args, resolve } = take("plugin:event|listen");
    assert.equal(args.event, event);
    if (!listeners.has(event)) listeners.set(event, new Map());
    listeners.get(event).set(++nextId, args.handler);
    resolve(nextId);
  }
  function queue(event, payload) {
    const batch = [...(listeners.get(event) ?? [])];
    return () => {
      for (const [id, handler] of batch) {
        const callback = callbacks.get(handler);
        if (callback) callback({ event, id, payload });
        else missing.push({ event, id });
      }
    };
  }
  return { take, acceptListen, queue, pending, sent, missing };
}

const changed = "portal-sniffer-changed";
const jobs = "portal-direct-status";
const tabA = "tab-a", tabB = "tab-b";

// Native already captured the listener ID before unregister; the JS handler is gone.
test("control: scope-level Tauri unlisten leaves a queued event without a callback", async (t) => {
  const native = bridge(t);
  const ready = listen(changed, () => assert.fail("detached listener"));
  native.acceptListen(changed);
  const stop = await ready;
  const queued = native.queue(changed, { tab_id: tabA });
  const settled = stop();
  queued();
  native.take("plugin:event|unlisten").resolve();
  await settled;
  assert.equal(native.missing.length, 1);
});

test("stop during pending registration, no consumers and repeated tab switches keep one native handler", async (t) => {
  const native = bridge(t);
  const changedEvent = documentTabEvent(changed);
  const abandoned = changedEvent(tabA, () => assert.fail("abandoned scope"));
  abandoned.stop();
  const received = [];
  const active = changedEvent(tabB, (payload) => received.push(payload.tab_id));
  native.acceptListen(changed);
  await Promise.all([abandoned.ready, active.ready]);
  native.queue(changed, { tab_id: tabA })();
  native.queue(changed, { tab_id: tabB })();
  const queued = native.queue(changed, { tab_id: tabB });
  active.stop();
  active.stop();
  queued();
  native.queue(changed, { tab_id: tabA })();
  const again = changedEvent(tabA, (payload) => received.push(payload.tab_id));
  await again.ready;
  native.queue(changed, { tab_id: tabB })();
  native.queue(changed, { tab_id: tabA })();
  again.stop();
  assert.deepEqual(received, [tabB, tabA]);
  assert.deepEqual(native.sent, ["plugin:event|listen"]);
  assert.deepEqual(native.missing, []);
  assert.deepEqual(native.pending, []);
});

test("shared registration failure rejects its consumers without retaining them; next scopes retry once", async (t) => {
  const native = bridge(t);
  const jobEvent = documentTabEvent(jobs);
  const first = jobEvent(tabA, () => assert.fail("failed registration consumer"));
  const second = jobEvent(tabB, () => assert.fail("failed registration consumer"));
  const failure = new Error("synthetic registration failure");
  native.take("plugin:event|listen").reject(failure);
  assert.deepEqual(await Promise.allSettled([first.ready, second.ready]), [
    { status: "rejected", reason: failure }, { status: "rejected", reason: failure },
  ]);
  let delivered = 0;
  const retry = jobEvent(tabA, () => delivered++);
  const joined = jobEvent(tabA, () => delivered++);
  native.acceptListen(jobs);
  await Promise.all([retry.ready, joined.ready]);
  native.queue(jobs, { tab_id: tabB })();
  native.queue(jobs, { tab_id: tabA })();
  assert.equal(delivered, 2);
  assert.deepEqual(native.sent, ["plugin:event|listen", "plugin:event|listen"]);
  assert.deepEqual(native.missing, []);
});

test("real sniffer watchers subscribe before reading and ignore old tab, revision and teardown", async (t) => {
  const native = bridge(t);
  const observations = [];
  const fail = (error) => assert.fail(String(error));
  const closed = watchSnifferPage(tabA, () => assert.fail("closed page"), fail);
  closed.stop();
  const watch = watchSnifferPage(tabB, (page) => observations.push(page?.revision), fail);
  native.acceptListen(changed);
  await new Promise(setImmediate);
  const page = { tab_id: tabB, epoch: "doc-b", revision: 8 };
  const view = native.take("portal_sniffer_view");
  assert.equal(view.args.tabId, tabB);
  view.resolve(page);
  await new Promise(setImmediate);
  native.queue(changed, { ...page, tab_id: tabA, page: null })();
  native.queue(changed, { ...page, page })();
  const next = { ...page, revision: 9 };
  native.queue(changed, { ...next, page: next })();
  const release = native.queue(changed, { ...next, revision: 10, page: null });
  watch.stop();
  release();
  const job = sniffer.jobStatus(tabB, ({ tab_id }) => observations.push(tab_id));
  native.acceptListen(jobs);
  await job.ready;
  native.queue(jobs, { tab_id: tabA })();
  native.queue(jobs, { tab_id: tabB })();
  job.stop();
  native.queue(jobs, { tab_id: tabB })();
  assert.deepEqual(observations, [8, 9, tabB]);
  assert.deepEqual(native.sent, ["plugin:event|listen", "portal_sniffer_view", "plugin:event|listen"]);
  assert.deepEqual(native.missing, []);
  assert.deepEqual(native.pending, []);
});
