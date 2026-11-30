// 职责：防止历史元数据兼容重新暴露第三方品牌，并回归一次性通知展示。
// 输入：前端 TypeScript / JSX、合成文案和模拟通知计时器。
// 输出：无应用进程、无外部请求的 Node 断言。
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { runInNewContext } from "node:vm";
import ts from "typescript";

const src = fileURLToPath(new URL("../src/", import.meta.url));
const brand = /billfish|\bbf\b/i;
const bindingPath = /^types\/generated\/Billfish(?:ImportPreview|ImportRequest|ImportResult|NotePolicy)(?:\.ts)?$/;
const historicalNotice = "已自动导入该目录中的历史整理信息（备注、标签、评分）";

function* sourceFiles(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* sourceFiles(path);
    else if (entry.isFile() && /\.tsx?$/.test(entry.name)) yield path;
  }
}

function visibleBrandLocations(file, text) {
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  const locations = [];
  function visit(node) {
    // Static UI copy can occur as JSX, a literal, or part of a template interpolation.
    if (ts.isStringLiteralLike(node) || ts.isTemplateLiteralToken(node) || ts.isJsxText(node)) {
      const parent = node.parent;
      const isBindingPath = ts.isImportDeclaration(parent) && parent.importClause?.isTypeOnly
        && parent.moduleSpecifier === node && node.text.startsWith(".")
        && bindingPath.test(join(dirname(file), node.text).replaceAll("\\", "/"));
      if (!isBindingPath && brand.test(node.text)) {
        const { line, character } = source.getLineAndCharacterOfPosition(node.getStart(source));
        locations.push(`${file}:${line + 1}:${character + 1}`);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return locations;
}

test("frontend JSX and string literals do not expose the legacy brand", () => {
  const files = [...sourceFiles(src)];
  assert.ok(files.some((path) => path.endsWith("App.tsx")));
  const violations = files.flatMap((path) => visibleBrandLocations(relative(src, path), readFileSync(path, "utf8")));
  assert.deepEqual(violations, []);
});

test("source check catches JSX, tooltip, templates, and escaped strings but not type identifiers", () => {
  const sample = [
    'import type { BillfishImportResult } from "../types/generated/BillfishImportResult";',
    'const BillfishCount = 1;',
    'const label = <p title="BF">旧版 BillFish 信息</p>;',
    'const text = `导入 ${BillfishCount} 项 billfish 信息`;',
    String.raw`const escaped = "\u0042F";`,
  ].join("\n");
  assert.deepEqual(visibleBrandLocations("components/sample.tsx", sample), [
    "components/sample.tsx:3:24", "components/sample.tsx:3:29", "components/sample.tsx:4:33", "components/sample.tsx:5:17",
  ]);
});

function mockNoticeBus() {
  const source = readFileSync(join(src, "lib/notice.ts"), "utf8");
  const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } });
  const exports = {};
  let timeout;
  const window = {
    clearTimeout() { timeout = undefined; },
    setTimeout(callback) { timeout = callback; return 1; },
  };
  runInNewContext(outputText, {
    exports, window, require: () => ({ useSyncExternalStore: (_subscribe, getSnapshot) => getSnapshot() }),
  });
  return { ...exports, expire: () => timeout() };
}

test("the import notice remains visible whether the operation summary arrives before or after it", () => {
  const summary = "已挂载 1 个目录";
  const before = mockNoticeBus();
  before.notify(summary);
  before.notifyQueued(historicalNotice);
  assert.equal(before.useNotice().text, summary);
  before.expire();
  assert.equal(before.useNotice().text, historicalNotice);
  before.expire();
  assert.equal(before.useNotice(), null);

  const after = mockNoticeBus();
  after.notifyQueued(historicalNotice);
  after.notify(summary);
  assert.equal(after.useNotice().text, historicalNotice);
  assert.equal(after.useNotice().tone, "info");
  after.dismissNotice();
  assert.equal(after.useNotice().text, summary);
  after.expire();
  assert.equal(after.useNotice(), null);
});
