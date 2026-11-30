// 职责：生成本地 YouTube 申诉草稿，并校验手选证书文本。
// 输入：已保存的版权字段、后端生效授权档及手选 .txt 的原始字节。
// 输出：无副作用的纯文本草稿、人工核对提示或易读的验证错误。
import type { AssetRights } from "../types/generated/AssetRights";
import type { RightsRule } from "../types/generated/RightsRule";

export const CERTIFICATE_MAX_BYTES = 256 * 1024;
export const DISPUTE_CHARACTER_LIMIT = 2000;
export const CERTIFICATE_MARKER = "--- Official License Certificate ---";
export const UNVERIFIED_WARNING = "当前素材为未核实状态，提交申诉前请人工核对授权有效性";
export const REFERENCE_WARNING = "仅参考 / 不可商用的素材不能生成申诉文本。";

export const SOURCE_PLATFORMS = ["Pixabay", "Pexels", "Freesound", "Mixkit", "FreePD", "Unsplash", "Openverse"] as const;

type TemplateRights = Pick<AssetRights, "source_platform" | "author_name" |
  "source_url" | "source_asset_id" | "license_label" | "certificate_text">;

type EffectiveBadge = RightsRule["effective_badge"];

const DISPUTE_INTRO = {
  pixabay_certified: "I am requesting a review of this Content ID claim. Please review the saved Pixabay license certificate and confirm that it covers this use.",
  free_commercial: "I am requesting a review of this Content ID claim. The asset is recorded as free for commercial use; please review the license information below.",
  attribution_commercial: "I am requesting a review of this Content ID claim. The recorded license permits commercial use with attribution. Please review the license and the required credit.",
  paid_commercial: "I am requesting a review of this Content ID claim. This asset is recorded under a paid commercial license. Please verify the applicable license terms and proof of purchase.",
  unverified: "I am requesting a manual review of this Content ID claim. I have not yet verified the license for this asset.",
} satisfies Record<Exclude<EffectiveBadge, "non_commercial">, string>;

function registeredLicense(rights: TemplateRights, badge: EffectiveBadge): string {
  if (badge === "pixabay_certified") return "Pixabay Content License";
  const name = rights.license_label.trim();
  if (name) return name;
  if (badge === "free_commercial" && rights.source_platform.trim().toLowerCase() === "pixabay") {
    return "Pixabay Content License";
  }
  return "";
}

export function buildDisputeTemplate(rights: TemplateRights, badge: EffectiveBadge) {
  if (badge === "non_commercial") return null;
  const unverified = badge === "unverified";
  const url = rights.source_url.trim();
  const platform = rights.source_platform.trim();
  const source = platform && url ? `${platform} (${url})` : platform || url;
  let text = [
    DISPUTE_INTRO[badge],
    "",
    `Asset Source: ${source || "Not provided"}`,
    `Creator: ${rights.author_name.trim() || "Not provided"}`,
    `Asset ID: ${rights.source_asset_id.trim() || "Not provided"}`,
    `License Type: ${unverified ? "Not verified" : registeredLicense(rights, badge) || "Not provided"}`,
  ].join("\n");
  if (rights.certificate_text !== "") text += `\n\n${CERTIFICATE_MARKER}\n${rights.certificate_text}`;
  const characters = Array.from(text).length;
  return { text, characters, overLimit: characters > DISPUTE_CHARACTER_LIMIT, warning: unverified ? UNVERIFIED_WARNING : null };
}

export function validateCertificateFile(name: string, byteLength: number): void {
  if (!/\.txt$/i.test(name)) throw new Error("请选择 .txt 格式的授权证书。");
  if (byteLength > CERTIFICATE_MAX_BYTES) throw new Error("授权证书不能超过 256 KiB。");
}

export function decodeCertificateFile(name: string, bytes: ArrayBuffer): string {
  validateCertificateFile(name, bytes.byteLength);
  try {
    // Keep a leading UTF-8 BOM as part of the original text, along with CRLF and whitespace.
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    throw new Error("无法读取证书：请选择有效的 UTF-8 文本文件。");
  }
}

export function isSavedHttpUrl(value: string): boolean {
  if (!/^https?:\/\/[^/?#]/i.test(value) || /[\s\\\p{Cc}]/u.test(value) || /%(?![\dA-F]{2})/i.test(value)) return false;
  const origin = value.match(/^https?:\/\/([^/?#]+)/i);
  if (!origin || origin[1].includes("@")) return false;
  const path = value.slice(origin[0].length).split(/[?#]/, 1)[0];
  if (path.split("/").some((part) => /^(?:\.|%2e){1,2}$/i.test(part))) return false;
  try {
    const url = new URL(value);
    return !!url.hostname && (url.protocol === "http:" || url.protocol === "https:");
  } catch {
    return false;
  }
}
