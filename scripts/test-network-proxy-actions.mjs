// 职责：离线验证主窗代理生命周期操作与浏览器错误卡入口。
// 输入：生产 TS/TSX、模拟 IPC 与浏览器工作区快照。
// 输出：Node 回归结果，不执行真实进程操作、不联网、不读写用户设置。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import ts from "typescript";
import * as proxyActions from "../src/components/networkProxyAction.ts";

const manual = { mode: "manual", manual_url: "http://127.0.0.1:7890" };
const latest = { network_proxy: manual, idle_secs: 217, close_to_tray: false, sync: { enabled: true } };
const freeze = () => {
  let release;
  const waiting = new Promise((resolve) => { release = resolve; });
  return { waiting, release };
};

function load(path, imports = {}) {
  const source = readFileSync(new URL(path, import.meta.url), "utf8");
  const { outputText } = ts.transpileModule(source, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX,
  } });
  const exports = {};
  const jsx = (type, props) => ({ type, props });
  runInNewContext(outputText, { exports, require: (name) => {
    if (name === "react/jsx-runtime") return { jsx, jsxs: jsx, Fragment: "fragment" };
    assert.ok(imports[name], `unhandled import ${name}`);
    return imports[name];
  } });
  return exports;
}

function fixture({ readError, writeError, restartError, writeBarrier } = {}) {
  const events = [];
  const { runProxyAction, runSettingsAction } = load("../src/components/settingsActions.ts", {
    "./networkProxyAction": proxyActions,
    "../api/ipc": {
      async getSettings() { events.push(["read"]); if (readError) throw readError; return latest; },
      async updateSettings(request) {
        events.push(["write", request]);
        if (writeError) throw writeError;
        if (writeBarrier) await writeBarrier.waiting;
        return { ...request, network_proxy: request.network_proxy ?? latest.network_proxy };
      },
    },
    "../api/lifecycle": {
      async restartClipEx() { events.push(["restart"]); if (restartError) throw restartError; },
      async quitClipEx() { events.push(["quit"]); },
    },
  });
  return { runProxyAction, runSettingsAction, events };
}

const preserved = { ...latest, network_proxy: null };

test("error-card restart preserves the latest settings and waits for disk before IPC", async () => {
  const writeBarrier = freeze();
  const { runProxyAction, events } = fixture({ writeBarrier });
  const result = runProxyAction("restart", null, (saved) => events.push(["saved", saved]));
  await Promise.resolve();
  assert.deepEqual(events, [["read"], ["write", preserved]]);
  writeBarrier.release();
  assert.equal(await result, manual);
  assert.deepEqual(events, [["read"], ["write", preserved], ["saved", manual], ["restart"]]);
});

test("restart from the proxy tab persists only the explicit mode change", async () => {
  const { runProxyAction, events } = fixture();
  const change = { mode: "direct", manual_url: null };
  assert.equal(await runProxyAction("restart", change), change);
  assert.deepEqual(events, [["read"], ["write", { ...latest, network_proxy: change }], ["restart"]]);
});

test("failed read or disk write does not invoke restart or announce a save", async () => {
  const error = new Error("synthetic settings error");
  for (const [failure, sequence] of [["readError", [["read"]]], ["writeError", [["read"], ["write", preserved]]]]) {
    const { runProxyAction, events } = fixture({ [failure]: error });
    await assert.rejects(runProxyAction("restart", null, () => assert.fail("announced a save")), (e) => e === error);
    assert.deepEqual(events, sequence);
  }
});

test("a rejected restart is reported separately after a committed proxy change", async () => {
  const { runProxyAction, events } = fixture({ restartError: new Error("synthetic restart error") });
  const change = { mode: "system", manual_url: null };
  await assert.rejects(runProxyAction("restart", change, (saved) => events.push(["saved", saved])), proxyActions.RestartAfterSaveError);
  assert.deepEqual(events, [["read"], ["write", { ...latest, network_proxy: change }], ["saved", change], ["restart"]]);
  await runProxyAction("quit", null);
  assert.deepEqual(events.at(-1), ["quit"]);
});

test("settings save and card restart share one guard; quit never saves draft data", async () => {
  const { runProxyAction, runSettingsAction, events } = fixture();
  const held = freeze();
  const settings = runSettingsAction(() => held.waiting);
  await assert.rejects(runProxyAction("restart", null), /设置操作仍在进行/);
  await assert.rejects(runProxyAction("quit", null), /设置操作仍在进行/);
  assert.deepEqual(events, []);
  held.release();
  await settings;
  await runProxyAction("save", manual);
  await runProxyAction("quit", null);
  assert.deepEqual(events, [["read"], ["write", { ...latest, network_proxy: manual }], ["quit"]]);
});

function find(node, predicate) {
  if (node == null || typeof node !== "object") return undefined;
  if (Array.isArray(node)) return node.map((child) => find(child, predicate)).find(Boolean);
  return predicate(node) ? node : find(node.props?.children, predicate);
}
const byAttr = (tree, name) => find(tree, (node) => Object.hasOwn(node.props ?? {}, name));
const flush = () => new Promise((resolve) => setImmediate(resolve));

test("main performance settings save before restarting and close-to-tray does not intercept explicit quit", async () => {
  const { runProxyAction, runSettingsAction, events } = fixture();
  const saved = { ...latest, close_to_tray: true, blacklist_processes: [] };
  const readState = ["performance", saved, "219"];
  let cursor = 0;
  const SettingsModal = load("../src/components/SettingsModal.tsx", {
    react: { lazy: () => null, useEffect: () => {}, useRef: (value) => ({ current: value }),
      useState: (value) => { const index = cursor++; return [index < readState.length ? readState[index] : value, () => {}]; } },
    "lucide-react": {}, "../ai/AiSettingsTab": {}, "./GuardStatusView": {}, "./NetworkProxySettingsTab": {},
    "./PreviewSettingsTab": {}, "./SyncSettingsTab": {}, "../update/UpdateSettingsTab": {},
    "../api/ipc": { async updateSettings(request) { events.push(["write", request]); } },
    "../api/lifecycle": { async restartClipEx() { events.push(["restart"]); } },
    "./networkProxyAction": proxyActions, "./settingsActions": { runProxyAction, runSettingsAction },
  }).SettingsModal;
  const tree = SettingsModal({});
  const restart = byAttr(tree, "data-settings-restart");
  assert.equal(restart.props.children, "保存并立即重启");
  assert.equal(restart.props.disabled, false);
  restart.props.onClick();
  await flush();
  const quit = byAttr(tree, "data-settings-quit");
  assert.equal(quit.props.children, "彻底退出 ClipEX");
  quit.props.onClick();
  await flush();
  assert.deepEqual(events.map(([event, value]) => value ? [event, { ...value }] : [event]), [
    ["write", { ...saved, idle_secs: 219, network_proxy: null }], ["restart"], ["quit"],
  ]);
});

test("proxy settings show restart with draft edits and block quit until saving the draft", async () => {
  const calls = [];
  const { NetworkProxySettingsTab } = load("../src/components/NetworkProxySettingsTab.tsx", {
    react: { useState: (value) => [typeof value === "object" ? manual : value, () => {}] },
    "./networkProxyAction": proxyActions,
  });
  const tree = NetworkProxySettingsTab({ saved: { mode: "system", manual_url: null }, saving: false,
    async onSave(action, change) { calls.push([action, { ...change }]); return change; } });
  assert.equal(byAttr(tree, "data-network-proxy-quit").props.disabled, true);
  const restart = byAttr(tree, "data-network-proxy-restart");
  assert.equal(restart.props.disabled, false);
  restart.props.onClick();
  await flush();
  assert.deepEqual(calls, [["restart", manual]]);
});

test("only a browser_egress error shows the in-place network restart action", () => {
  const PortalNetworkRestart = () => null;
  const { PortalStatusOverlay } = load("../src/portal/PortalStatusOverlay.tsx", {
    "./PortalNetworkRestart": { PortalNetworkRestart },
  });
  const retry = () => {};
  const openNetworkSettings = () => {};
  const render = (status, stage = "browser_egress") => PortalStatusOverlay({
    status, retry, openNetworkSettings, diagnostic: { stage, code: "synthetic", message: "测试" },
  });
  const card = find(render("error"), (node) => node.type === PortalNetworkRestart);
  assert.equal(card.props.retry, retry);
  assert.equal(card.props.openNetworkSettings, openNetworkSettings);
  for (const [status, stage] of [["error", "navigation"], ["guard_paused"], ["booting"], ["ready"], ["sleeping"]]) {
    assert.equal(find(render(status, stage), (node) => node.type === PortalNetworkRestart), undefined);
  }
  const navOverlay = render("error", "navigation");
  const navSettings = byAttr(navOverlay, "data-portal-open-network-settings");
  assert.equal(navSettings.props.onClick, openNetworkSettings);
  assert.equal(byAttr(render("guard_paused"), "data-portal-open-network-settings"), undefined);
});

test("the browser error card triggers the shared restart action without opening settings", async () => {
  const calls = [];
  const { PortalNetworkRestart } = load("../src/portal/PortalNetworkRestart.tsx", {
    react: { useState: (value) => [value, () => {}], useRef: (value) => ({ current: value }) },
    "../components/networkProxyAction": proxyActions,
    "../components/settingsActions": { async runProxyAction(...args) { calls.push(args); } },
  });
  const settings = () => assert.fail("single-click restart must not open settings");
  const tree = PortalNetworkRestart({ openNetworkSettings: settings, retry: () => {} });
  const restart = byAttr(tree, "data-portal-network-restart");
  assert.equal(restart.props.children, "保存并立即重启");
  restart.props.onClick();
  restart.props.onClick();
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].slice(0, 2), ["restart", null]);
});

test("return to library stays available independently of native readiness or busy state", () => {
  const { PortalTabs } = load("../src/portal/PortalTabs.tsx", {
    react: { useLayoutEffect: () => {}, useRef: (value) => ({ current: value }) },
    "lucide-react": {},
  });
  let leaves = 0;
  for (const status of ["ready", "error", "sleeping"]) {
    const tab = { tab_id: "tab-1", kind: "web", title: "页面", status };
    const tree = PortalTabs({ workspace: {
      busy: true, view: { active_tab_id: tab.tab_id, tabs: [tab] }, leave: () => { leaves++; },
    } });
    const button = byAttr(tree, "data-portal-return-library");
    assert.equal(button.type, "button");
    assert.ok(!button.props.disabled);
    button.props.onClick();
  }
  assert.equal(leaves, 3);
});
