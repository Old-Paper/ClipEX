// 职责：验证版权标识七档呈现与批量音视频选择规则。
// 输入：运行时呈现配置与已加载、仅全选捕获的合成素材。
// 输出：固定顺序、中文文案、色值和素材选择的 Node TAP 断言。
import assert from "node:assert/strict";
import { test } from "node:test";
import { automaticCopyrightLabel, COPYRIGHT_LABELS, COPYRIGHT_STATUSES, eligibleCopyrightIds } from "../src/lib/copyrightStatus.ts";

test("automatic labels distinguish source license, saved evidence and missing certificate", () => {
  assert.equal(automaticCopyrightLabel("copyright_free", "pexels"), "免费许可（按来源条款使用） · 自动 · 来源：pexels");
  assert.equal(automaticCopyrightLabel("licensed_with_cert", null), "有证书（已保存凭证） · 自动");
  assert.equal(automaticCopyrightLabel("licensed_missing_cert", "pixabay"), "缺证书（建议补存授权） · 自动 · 来源：pixabay");
});

test("copyright markers preserve all seven statuses, labels and colors in order", () => {
  assert.deepEqual(COPYRIGHT_STATUSES.map((status) => [status, ...Object.values(COPYRIGHT_LABELS[status])]), [
    ["copyright_free", "无版权（CC0 / 免证）", "#10B981"],
    ["licensed_with_cert", "有证书（已持授权）", "#38BDF8"],
    ["licensed_missing_cert", "缺证书（待补凭证）", "#F59E0B"],
    ["attribution_required", "需署名（CC-BY）", "#A78BFA"],
    ["non_commercial", "限非商（禁盈利）", "#FB923C"],
    ["copyrighted", "有版权（高风险）", "#EF4444"],
    ["unknown_pending", "待核实（来源不明）", "#94A3B8"],
  ]);
});

test("mixed selections include unloaded audio and video from select all, but not known non-AV", () => {
  const loaded = new Map([["image", "image"], ["audio", "audio"], ["other", "other"], ["untyped", null], ["video", "video"]]);
  const selected = ["image", "audio", "unloaded-av", "other", "untyped", "unloaded-unknown", "video"];
  assert.deepEqual(eligibleCopyrightIds(selected, (id) => loaded.get(id), new Set(["unloaded-av", "untyped", "image"])),
    ["audio", "unloaded-av", "video"]);
});
