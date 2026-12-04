// 职责：离线验证备注写队列的版本接力、双稿隔离和恢复。
// 输入：受控 IPC 回执、合成备注和系统临时草稿目录。
// 输出：Node TAP 断言；测试结束清理临时文件。
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { createNoteWrites } from "../src/hooks/noteWrites.ts";

const saved = (updated_at) => ({ status: "saved", updated_at, has_note: true });
const conflict = (body, updated_at) => ({ status: "conflict", body, updated_at });
const ignore = () => {};

function controlledWrites(storage) {
  const calls = [];
  const store = createNoteWrites((id, body, expected) => {
    const reply = Promise.withResolvers();
    calls.push({ request: [id, body, expected], ...reply });
    return reply.promise;
  }, storage);
  const requests = () => calls.map(({ request }) => request);
  return { ...store, calls, requests };
}

test("queued autosaves serialize and take the preceding successful baseline", async () => {
  const { open, calls, requests } = controlledWrites();
  const editor = open("asset", "base", 10);
  const receipts = [];
  const onSaved = (id, result) => receipts.push([id, result.updated_at]);
  editor.change("first");
  const drained = editor.flush(onSaved);
  await Promise.resolve();
  editor.change("second");
  assert.equal(editor.flush(onSaved), drained);
  assert.deepEqual(requests(), [["asset", "first", 10]]);
  calls[0].resolve(saved(11));
  await Promise.resolve();
  assert.deepEqual(requests(), [["asset", "first", 10], ["asset", "second", 11]]);
  calls[1].resolve(saved(12));
  await drained;
  assert.deepEqual(receipts, [["asset", 11], ["asset", 12]]);
  assert.equal(editor.snapshot().phase, "saved");
  editor.change("third");
  const third = editor.flush(onSaved);
  await Promise.resolve();
  assert.deepEqual(requests().at(-1), ["asset", "third", 12]);
  calls[2].resolve(saved(13));
  await third;
});

test("a flush right after drain completion cannot attach to the finished write", async () => {
  const { open, calls, requests } = controlledWrites();
  const editor = open("asset", "base", 10);
  let next;
  editor.change("first");
  const first = editor.flush(() => queueMicrotask(() => {
    editor.change("second");
    next = editor.flush(ignore);
  }));
  await Promise.resolve();
  calls[0].resolve(saved(11));
  await first;
  assert.deepEqual(requests(), [["asset", "first", 10], ["asset", "second", 11]]);
  calls[1].resolve(saved(12));
  await next;
});

test("a receipt advances an unflushed draft without skipping its debounce", async () => {
  const { open, calls, requests } = controlledWrites();
  const editor = open("asset", "base", null);
  editor.change("first");
  const first = editor.flush(ignore);
  await Promise.resolve();
  editor.change("second");
  editor.flush(ignore);
  editor.change("third, still typing");
  calls[0].resolve(saved(1));
  await Promise.resolve();
  assert.deepEqual(requests(), [["asset", "first", null], ["asset", "second", 1]]);
  calls[1].resolve(saved(2));
  await first;
  assert.equal(editor.snapshot().phase, "dirty");
  assert.equal(editor.snapshot().body, "third, still typing");
  const third = editor.flush(ignore);
  await Promise.resolve();
  assert.deepEqual(requests().at(-1), ["asset", "third, still typing", 2]);
  calls[2].resolve(saved(3));
  await third;
});

test("a conflict freezes pending writes and survives selection, then overwrite rechecks the server", async () => {
  const { open, calls, requests, wait } = controlledWrites();
  const editor = open("first", "", null);
  const receipts = [];
  const onSaved = (_, result) => receipts.push(result);
  editor.change("my old draft");
  const result = editor.flush(onSaved);
  await Promise.resolve();
  editor.change("my complete\nlocal draft");
  editor.flush(onSaved);
  const remote = conflict("MCP\ncreated a note", 30);
  calls[0].resolve(remote);
  await result;
  assert.deepEqual(receipts, []);
  assert.equal(editor.snapshot().body, "my complete\nlocal draft");
  assert.deepEqual(editor.snapshot().conflict, remote);
  await editor.flush(onSaved); // asset switch / layout cleanup
  await wait("first");

  const other = open("other", "its own note", 50);
  other.change("its own edit");
  const otherWrite = other.flush(onSaved);
  await Promise.resolve();
  calls[1].resolve(saved(51));
  await otherWrite;
  assert.strictEqual(open("first", "new detail while away", 40), editor);
  assert.deepEqual(requests(), [["first", "my old draft", null], ["other", "its own edit", 50]]);

  const overwrite = editor.resolve("overwrite", onSaved);
  await Promise.resolve();
  assert.deepEqual(requests().at(-1), ["first", "my complete\nlocal draft", 30]);
  calls[2].resolve(conflict("even newer remote", 41));
  await overwrite;
  assert.equal(editor.snapshot().body, "my complete\nlocal draft");
  assert.equal(editor.snapshot().conflict.body, "even newer remote");
  const retry = editor.resolve("overwrite", onSaved);
  await Promise.resolve();
  assert.deepEqual(requests().at(-1), ["first", "my complete\nlocal draft", 41]);
  calls[3].resolve(saved(42));
  await retry;
  assert.equal(editor.snapshot().conflict, null);
  assert.equal(editor.snapshot().updatedAt, 42);
  assert.deepEqual(receipts, [saved(51), saved(42)]);
});

test("a failed explicit overwrite keeps both drafts and does not resume autosave", async () => {
  const remote = conflict("remote\nbody", 8);
  const { open, calls, requests } = controlledWrites({
    load: () => ({ body: "my\nnotes", updatedAt: 6, conflict: remote }),
    update: ignore,
  });
  const editor = open("asset", "ignored", 9);
  const overwrite = editor.resolve("overwrite", ignore);
  await Promise.resolve();
  assert.equal(editor.snapshot().phase, "saving");
  assert.deepEqual(editor.snapshot().conflict, remote);
  editor.resolve("adopt", ignore);
  calls[0].reject(new Error("writer unavailable"));
  await overwrite;
  assert.equal(editor.snapshot().body, "my\nnotes");
  assert.deepEqual(editor.snapshot().conflict, remote);
  assert.equal(editor.snapshot().phase, "failed");
  await editor.flush(ignore);
  assert.deepEqual(requests(), [["asset", "my\nnotes", 8]]);
  const retry = editor.resolve("overwrite", ignore);
  await Promise.resolve();
  calls[1].resolve(saved(9));
  await retry;
  assert.equal(editor.snapshot().conflict, null);
});

test("merge preserves both full drafts and requires manual save; adopt never writes", async () => {
  const remote = conflict("other\nnotes", 8);
  const { open, calls, requests } = controlledWrites({
    load: () => ({ body: "my\nnotes", updatedAt: 6, conflict: remote }),
    update: ignore,
  });
  const merge = open("merge", "ignored", 9);
  merge.resolve("merge", ignore);
  assert.equal(merge.snapshot().body, "—— 我的草稿 ——\nmy\nnotes\n\n—— 最新版本 ——\nother\nnotes");
  assert.equal(merge.snapshot().conflict, null);
  merge.change("edited merged draft");
  await merge.flush(ignore);
  assert.deepEqual(requests(), []);
  const explicit = merge.flush(ignore, true);
  await Promise.resolve();
  assert.deepEqual(requests(), [["merge", "edited merged draft", 8]]);
  calls[0].resolve(saved(9));
  await explicit;

  const adopt = open("adopt", "ignored", 9);
  adopt.resolve("adopt", ignore);
  assert.equal(adopt.snapshot().body, remote.body);
  assert.equal(adopt.snapshot().updatedAt, remote.updated_at);
  assert.equal(adopt.snapshot().phase, "idle");
  assert.equal(adopt.snapshot().conflict, null);
  await adopt.flush(ignore);
  assert.equal(calls.length, 1);
});

test("window recreation reloads both drafts from local storage without saving", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "clipex-note-writes-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, "draft.json");
  const storage = {
    load() {
      try { return JSON.parse(readFileSync(file, "utf8")); }
      catch (err) { if (err.code === "ENOENT") return null; throw err; }
    },
    update(_id, draft) {
      if (draft) writeFileSync(file, JSON.stringify(draft));
      else rmSync(file, { force: true });
    },
  };
  const before = controlledWrites(storage);
  const editor = before.open("asset", "base", 15);
  editor.change("uncommitted\nlocal body");
  const write = editor.flush(ignore);
  await Promise.resolve();
  before.calls[0].resolve(conflict("remote\nbody", 16));
  await write;
  const recreated = controlledWrites(storage);
  const recovered = recreated.open("asset", "even newer body", 17);
  assert.equal(recovered.snapshot().body, "uncommitted\nlocal body");
  assert.deepEqual(recovered.snapshot().conflict, conflict("remote\nbody", 16));
  await recovered.flush(ignore);
  assert.deepEqual(recreated.requests(), []);
  recovered.resolve("adopt", ignore);
  assert.equal(storage.load(), null);
});
