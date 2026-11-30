// 职责：在 Node 中验证 MCP 界面与生产代码共用的规则。
// 输入：端口草稿、脱敏状态样本、按新到旧排列的历史及错误。
// 输出：端口边界、令牌不回显、撤销选择和建议的自动验收结果。
import assert from "node:assert/strict";
import test from "node:test";
import { formatMcpClientConfig, latestUndoableBatch, mcpTokenLabel, mcpUndoAdvice, mcpWriteHelp, parseMcpPort } from "../src/mcp/configRules.mjs";

test("accepts only decimal integer ports from 1024 to 65535", () => {
  assert.equal(parseMcpPort("1024"), 1024);
  assert.equal(parseMcpPort("39173"), 39173);
  assert.equal(parseMcpPort("65535"), 65535);
  for (const invalid of ["", "0", "1023", "65536", "1e4", "2.5", "+1234", "-1234", "0x1000", " 1024", "1024\n", "１０２４"]) {
    assert.equal(parseMcpPort(invalid), null, JSON.stringify(invalid));
  }
});

test("only renders the four-character URL-safe suffix from status", () => {
  assert.equal(mcpTokenLabel({ has_token: false, token_suffix: "fake" }), "未生成");
  assert.equal(mcpTokenLabel({ has_token: true, token_suffix: "x_0-", token: "synthetic-complete-value" }), "••••x_0-");
  assert.equal(mcpTokenLabel({ has_token: true, token_suffix: null }), "已生成");
  assert.equal(mcpTokenLabel({ has_token: true, token_suffix: "Bearer synthetic-complete-value" }), "已生成");
  assert.equal(mcpTokenLabel({ has_token: true, token_suffix: "x_0-\n" }), "已生成");
});

test("latest undoable batch skips newer undone entries without rearranging history", () => {
  const newest = { batch_id: "c", undone: true };
  const previous = { batch_id: "b", undone: false };
  const oldest = { batch_id: "a", undone: false };
  const history = [newest, previous, oldest];
  assert.equal(latestUndoableBatch(history), previous);
  assert.deepEqual(history, [newest, previous, oldest]);
  assert.equal(latestUndoableBatch([newest]), null);
  assert.equal(latestUndoableBatch([]), null);
});

test("formats a pasteable client config without broadening the endpoint", () => {
  const url = "http://127.0.0.1:39173/mcp";
  const Authorization = `Bearer ${"x".repeat(43)}`;
  const config = { mcpServers: { clipex: { type: "http", url, headers: { Authorization } } } };
  assert.equal(formatMcpClientConfig(JSON.stringify(config), 39173), JSON.stringify(config, null, 2));
  assert.throws(() => formatMcpClientConfig(JSON.stringify(config), 39174));
  assert.throws(() => formatMcpClientConfig(JSON.stringify(config).replace("127.0.0.1", "example.test"), 39173));
  assert.match(mcpWriteHelp, /永不删除文件或修改版权证书/);
});

test("undo conflicts recommend a concrete next step", () => {
  assert.match(mcpUndoAdvice({ code: "file_conflict" }), /目标占用/);
  assert.match(mcpUndoAdvice({ code: "mcp_batch_unavailable" }), /最近批次/);
  assert.match(mcpUndoAdvice({ code: "scan_busy" }), /等待/);
  assert.match(mcpUndoAdvice({ code: "mcp_recovery_conflict" }), /核对上次整理/);
});
