// 职责：验证新手引导启动门槛、手动打开和失败后重试。
// 输入：实际使用的纯前端状态与模拟文件系统／IPC，不读用户资料。
// 输出：Node TAP 结果；任一断言失败即返回非零状态。
import assert from "node:assert/strict";
import { test } from "node:test";
import { automaticOpening, directoryName, finishLibrary, nextOpening, previewDirectory } from "../src/onboarding/flow.ts";

const fresh = { supported: true, allowed: true, completed: false, rootCount: 0 };
const preferences = { close_to_tray: false, ignore_sidecar_files: true };

test("fresh profile opens only after roots, settings and environment are known", () => {
  for (const key of ["allowed", "completed", "rootCount"]) {
    assert.equal(automaticOpening({ ...fresh, [key]: null }), "pending");
  }
  assert.equal(nextOpening("pending", automaticOpening(fresh)), "open");
});

test("upgrade with mounted roots and skipped profile do not open automatically", () => {
  assert.equal(automaticOpening({ ...fresh, rootCount: 2 }), "settled");
  assert.equal(automaticOpening({ ...fresh, completed: true }), "settled");
  assert.equal(nextOpening("settled", automaticOpening(fresh)), "settled", "detach within session must not reopen");
  assert.equal(nextOpening("open", "dismiss"), "settled");
});

test("browser and isolated runs suppress only automatic onboarding", () => {
  for (const gated of [{ supported: false }, { allowed: false }]) {
    const opening = automaticOpening({ ...fresh, ...gated });
    assert.equal(opening, "settled");
    assert.equal(nextOpening(opening, "manual"), "open");
  }
});

test("manual reopen is independent of roots and survived asynchronous startup", () => {
  const opening = nextOpening("pending", "manual");
  assert.equal(nextOpening(opening, automaticOpening({ ...fresh, rootCount: 3, completed: true })), "open");
  assert.equal(nextOpening("settled", "manual"), "open");
});

test("path preview and automatic name handle drive roots, separators and UNC paths", () => {
  assert.equal(previewDirectory(" C:\\ ", "ClipEX_Assets"), "C:\\ClipEX_Assets");
  assert.equal(previewDirectory("D:/素材/", "库"), "D:/素材\\库");
  assert.equal(previewDirectory("", "库"), "");
  assert.equal(directoryName("\\\\server\\share\\素材\\"), "素材");
  assert.equal(directoryName("C:\\"), "C:");
});

test("finish mounts existing directory without creating it, then saves preferences", async () => {
  const calls = [];
  const rootId = await finishLibrary({ path: "D:\\existing", name: null }, preferences, { createdPath: null }, {
    create: async () => assert.fail("must not create an existing directory"),
    mount: async (path) => { calls.push(path); return "root"; },
    complete: async (values) => { calls.push(values); },
  });
  assert.equal(rootId, "root");
  assert.deepEqual(calls, ["D:\\existing", preferences]);
});

test("new directory is created once and reused after mount and settings failures", async () => {
  const directory = { path: "D:\\parent", name: "ClipEX_Assets" };
  const progress = { createdPath: null };
  const calls = [];
  let mountAttempts = 0, saveAttempts = 0;
  const operations = {
    create: async (parent, name) => { calls.push("create"); return `${parent}\\${name}`; },
    mount: async (path) => {
      assert.equal(path, "D:\\parent\\ClipEX_Assets");
      calls.push("mount");
      if (++mountAttempts === 1) throw new Error("mount refresh failed");
      return "root";
    },
    complete: async () => {
      calls.push("save");
      if (++saveAttempts === 1) throw new Error("settings failed");
    },
  };
  await assert.rejects(finishLibrary(directory, preferences, progress, operations), /mount refresh failed/);
  await assert.rejects(finishLibrary(directory, preferences, progress, operations), /settings failed/);
  assert.equal(await finishLibrary(directory, preferences, progress, operations), "root");
  assert.deepEqual(calls, ["create", "mount", "mount", "save", "mount", "save"]);
});

test("failed create does not mount or save anything", async () => {
  const progress = { createdPath: null };
  await assert.rejects(finishLibrary({ path: "D:\\parent", name: "taken" }, preferences, progress, {
    create: async () => { throw new Error("directory already exists"); },
    mount: async () => assert.fail("must not mount after failed creation"),
    complete: async () => assert.fail("must not persist completion"),
  }), /already exists/);
  assert.equal(progress.createdPath, null);
});
