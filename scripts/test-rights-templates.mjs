// 职责：在 Node 中回归申诉草稿和授权证书文件校验。
// 输入：生产纯函数与人工构造的来源、生效授权档及文件字节。
// 输出：node --test scripts/test-rights-templates.mjs 的断言结果。
import assert from "node:assert/strict";
import test from "node:test";
import {
  buildDisputeTemplate, CERTIFICATE_MAX_BYTES, decodeCertificateFile,
  isSavedHttpUrl, UNVERIFIED_WARNING, validateCertificateFile,
} from "../src/lib/rightsTemplates.ts";

const complete = {
  source_platform: "Pixabay",
  author_name: "Example Author",
  source_url: "https://example.invalid/clipex/asset/12",
  source_asset_id: "12",
  license_label: "",
  certificate_text: "",
};

const empty = {
  ...complete, source_platform: "", author_name: "", source_url: "", source_asset_id: "",
};

const encode = (text) => new TextEncoder().encode(text).buffer;

const freeDispute = (rights) => buildDisputeTemplate(rights, "free_commercial");

test("free-commercial draft uses ordered metadata and Pixabay's default license", () => {
  const text = "I am requesting a review of this Content ID claim. The asset is recorded as free for commercial use; please review the license information below.\n\n" +
    "Asset Source: Pixabay (https://example.invalid/clipex/asset/12)\nCreator: Example Author\nAsset ID: 12\nLicense Type: Pixabay Content License";
  assert.deepEqual(freeDispute(complete), { text, characters: text.length, overLimit: false, warning: null });
  assert.match(freeDispute({ ...complete, source_platform: "  PIXABAY   " }).text, /License Type: Pixabay Content License$/);
  assert.match(freeDispute({ ...complete, license_label: "Custom license" }).text, /License Type: Custom license$/);
  assert.match(freeDispute({ ...complete, source_platform: "Independent creator" }).text, /License Type: Not provided$/);
});

test("attribution-commercial does not guess Creative Commons or royalty-free terms", () => {
  const result = buildDisputeTemplate({ ...complete, license_label: "Example Attribution License" }, "attribution_commercial");
  assert.match(result.text, /permits commercial use with attribution/);
  assert.match(result.text, /License Type: Example Attribution License$/);
  assert.doesNotMatch(result.text, /Creative Commons|royalty-free|Pixabay Content License/);
  assert.equal(result.warning, null);
});

test("non-commercial blocks dispute generation; unverified warns without claiming authorization", () => {
  assert.equal(buildDisputeTemplate({ ...complete, certificate_text: "certificate" }, "non_commercial"), null);
  const result = buildDisputeTemplate({ ...complete, license_label: "Unconfirmed license" }, "unverified");
  assert.equal(result.warning, UNVERIFIED_WARNING);
  assert.match(result.text, /I have not yet verified the license for this asset\./);
  assert.match(result.text, /License Type: Not verified$/);
  assert.doesNotMatch(result.text, /Unconfirmed license|royalty-free|Pixabay Content License/);
});

test("dispute supplies readable missing fields, with no faux links, punctuation or certificate header", () => {
  const { text } = freeDispute(empty);
  assert.match(text, /Asset Source: Not provided\nCreator: Not provided\nAsset ID: Not provided\nLicense Type: Not provided$/);
  assert.doesNotMatch(text, /Official License Certificate|undefined|null|\(\)/);
  assert.match(freeDispute({ ...empty, source_url: complete.source_url }).text,
    /Asset Source: https:\/\/example\.invalid\/clipex\/asset\/12\n/);
  assert.match(freeDispute({ ...empty, source_platform: "FreePD" }).text, /Asset Source: FreePD\n/);
});

test("dispute appends exact certificate and flags >2000 characters without truncation", () => {
  const original = "\ufeff  License title\r\n<script>Not HTML</script>\r\n来源：例\n \t";
  const base = freeDispute(complete).text;
  const prefix = `${base}\n\n--- Official License Certificate ---\n`;
  assert.equal(freeDispute({ ...complete, certificate_text: original }).text, prefix + original);
  const fit = "🟢".repeat(2000 - prefix.length);
  assert.equal(freeDispute({ ...complete, certificate_text: fit }).overLimit, false);
  const long = freeDispute({ ...complete, certificate_text: fit + "a" });
  assert.equal(long.overLimit, true);
  assert.equal(long.characters, 2001);
  assert.equal(long.text, prefix + fit + "a");
});

test("Pixabay certificate and paid license drafts request review without making unsupported claims", () => {
  const certified = buildDisputeTemplate({ ...complete, certificate_text: "fixture only\n" }, "pixabay_certified");
  assert.match(certified.text, /review the saved Pixabay license certificate and confirm that it covers this use/);
  assert.match(certified.text, /License Type: Pixabay Content License\n\n--- Official License Certificate ---\nfixture only\n$/);
  const paid = buildDisputeTemplate({ ...complete, license_label: "My Paid License" }, "paid_commercial");
  assert.match(paid.text, /verify the applicable license terms and proof of purchase/);
  assert.match(paid.text, /License Type: My Paid License$/);
  assert.doesNotMatch(paid.text, /royalty-free|Pixabay Content License|verified purchase/);
});

test("certificate import enforces raw byte cap, .txt extension and fatal UTF-8 without rewriting", () => {
  const original = "\ufeff Unicode™ 证书\r\n\tnext line\r\n";
  assert.equal(decodeCertificateFile("proof.TXT", encode(original)), original);
  assert.equal(decodeCertificateFile("empty.txt", new ArrayBuffer(0)), "");
  const exact = "€".repeat(Math.floor(CERTIFICATE_MAX_BYTES / 3)) + "a";
  assert.equal(encode(exact).byteLength, CERTIFICATE_MAX_BYTES);
  assert.equal(decodeCertificateFile("exact.txt", encode(exact)), exact);
  assert.throws(() => decodeCertificateFile("long.txt", encode(exact + "a")), /256 KiB/);
  assert.throws(() => validateCertificateFile("long.txt", CERTIFICATE_MAX_BYTES + 1), /256 KiB/);
  assert.throws(() => decodeCertificateFile("proof.txt.exe", encode(original)), /\.txt/);
  for (const bad of [[0xc3, 0x28], [0xef, 0xbb], [0xff, 0xfe], [0xed, 0xa0, 0x80]]) {
    assert.throws(() => decodeCertificateFile("bad.txt", Uint8Array.from(bad).buffer), /UTF-8/);
  }
});

test("source helper accepts public-shaped absolute HTTP(S) URLs only", () => {
  for (const url of ["https://example.invalid/path#anchor", "HTTP://example.invalid:80", "https://example.invalid/%E8%AF%81?q=a%20b"]) {
    assert.equal(isSavedHttpUrl(url), true, url);
  }
  for (const url of ["", "https://", "http:///example.invalid", "https:example.invalid", "https://@example.invalid",
    "https://user:pass@example.invalid", "https://example.invalid/a%ZZ", "https://example.invalid/a b",
    "https://example.invalid/a\\b", "https://example.invalid/a/%2e%2e/b", "https://example.invalid/a/./b",
    "https://example.invalid//a\u0000b", "file:///proof.txt", "javascript:alert(1)", "//example.invalid"]) {
    assert.equal(isSavedHttpUrl(url), false, url);
  }
});
