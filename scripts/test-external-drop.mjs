// 职责：验证主窗原生投放和 DOM 非本地项提示，不调用真实选择器或读取素材。
// 输入：运行中的 hook、模拟 Tauri 事件、文件批次和拖动独占锁。
// 输出：缺失 Enter、乱序悬停、内部回声、非本地放下和卸载监听的断言。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import ts from "typescript";

function load(path, imports = {}, globals = {}) {
  const src = readFileSync(new URL(path, import.meta.url), "utf8");
  const code = ts.transpileModule(src, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } });
  const exports = {};
  runInNewContext(code.outputText, { exports, require: (id) => { assert.ok(imports[id], id); return imports[id]; }, ...globals });
  return exports;
}

function fixture() {
  const imports = [], notices = [], listeners = new Map();
  const lock = load("../src/lib/dragLock.ts");
  const { isNonlocalDrop, NONLOCAL_DROP } = load("../src/lib/externalDrop.ts");
  let native, dispose;
  const hit = { closest: () => ({}) };
  const window = {
    devicePixelRatio: 1.5,
    addEventListener: (name, fn) => listeners.set(name, fn),
    removeEventListener: (name) => listeners.delete(name),
  };
  const { useExternalDrop } = load("../src/hooks/useExternalDrop.ts", {
    react: { useRef: (current) => ({ current }), useState: () => [null, () => {}], useEffect: (fn) => { dispose = fn(); } },
    "@tauri-apps/api/webviewWindow": { getCurrentWebviewWindow: () => ({ onDragDropEvent: async (cb) => { native = cb; return () => {}; } }) },
    "../api/ipc": { errorText: String }, "../lib/dragLock": lock,
    "../lib/externalDrop": { isNonlocalDrop, NONLOCAL_DROP },
    "../lib/folderSidebar": { folderLocation: () => null, folderRow: () => null },
    "../lib/media": { baseName: (p) => p.split('\\').at(-1) }, "../lib/notice": { notify: (text) => notices.push(text) },
    "../preview/engine": { cancelHover: () => {} },
  }, { window, document: { elementFromPoint: () => hit } });
  useExternalDrop({ rootId: "r", folderRelPath: "child", roots: [{ root_id: "r", display_path: "C:\\work" }],
    crossSearch: false, importDrop: (paths, target) => imports.push([paths, target?.absolutePath]) });
  return { send: (type, paths) => native({ payload: { type, paths, position: { x: 30, y: 30 } } }),
    dispose, lock, imports, notices, listeners, hit };
}

test("Drop with omitted or interrupted Enter imports a whole batch; outgoing echo is ignored", () => {
  const f = fixture();
  const files = ["C:\\A.png", "C:\\folder"];
  f.send("drop", files);
  f.send("enter", files); f.send("leave"); f.send("drop", files);
  assert.deepEqual(f.imports, [[files, "C:\\work\\child"], [files, "C:\\work\\child"]]);
  const release = f.lock.acquireDrag("asset");
  f.send("enter", files); f.send("drop", files); release();
  assert.equal(f.imports.length, 2);
  f.dispose();
  assert.equal(f.listeners.size, 0);
});

test("empty native batch and DOM web/chat data show guidance without importing paths", () => {
  const f = fixture();
  f.send("drop", []);
  const event = { type: "drop", target: f.hit, dataTransfer: { types: ["text/uri-list"], files: [] }, preventDefault() {} };
  f.listeners.get("drop")(event);
  f.listeners.get("dragstart")(); f.listeners.get("drop")(event);
  f.listeners.get("drop")({ ...event, dataTransfer: { types: ["Files", "text/plain"], files: [{}] } });
  f.listeners.get("drop")({ ...event, dataTransfer: { types: ["Files"], files: [] } });
  assert.equal(f.notices.length, 3);
  assert.match(f.notices[0], /先保存/);
  assert.equal(f.imports.length, 0);
  f.dispose();
});
