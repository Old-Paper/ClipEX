// 职责：保存素材网的本机 UI 偏好，不提供任何本地文件权限。
// 输入：Rust 已验证的自定义站点和用户的下载选项。
// 输出：下次启动的站点、归档模式、网页标签、证书和新建标签语言偏好；不会激活网页。
import type { PortalMode } from "../types/generated/PortalMode";
import type { PortalSite } from "../types/generated/PortalSite";

const PREFIX = "clipex.portal.";
export const MAX_CUSTOM_SITES = 16;

function read(key: string): unknown {
  try { return JSON.parse(window.localStorage.getItem(PREFIX + key) ?? "null"); }
  catch { return null; }
}

function save(key: string, value: unknown) {
  try { window.localStorage.setItem(PREFIX + key, JSON.stringify(value)); }
  catch { /* Browser storage can be disabled. */ }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isCustomSite(site: unknown): site is PortalSite {
  return isRecord(site) && typeof site.id === "string" && site.id.startsWith("custom-")
    && typeof site.name === "string" && typeof site.url === "string";
}

export function readCustomSites(): PortalSite[] {
  const sites = read("sites");
  return Array.isArray(sites) ? sites.filter(isCustomSite).slice(0, MAX_CUSTOM_SITES) : [];
}

export const saveCustomSites = (sites: PortalSite[]) => save("sites", sites);

export function readOpenTabs(): string[] {
  const tabs = read("open-tabs");
  if (!Array.isArray(tabs)) return ["pixabay"];
  return [...new Set(tabs.filter((id): id is string => typeof id === "string" && id.length > 0 && id.length <= 80))]
    .slice(0, MAX_CUSTOM_SITES + 7);
}

export const saveOpenTabs = (ids: string[]) => save("open-tabs", ids);

export const readMode = (): PortalMode => read("mode") === "silent" ? "silent" : "archive";
export const saveMode = (mode: PortalMode) => save("mode", mode);
export const readWebTags = () => read("include-web-tags") !== false;
export const saveWebTags = (enabled: boolean) => save("include-web-tags", enabled);
export const readCertificates = () => read("include-certificate") !== false;
export const saveCertificates = (enabled: boolean) => save("include-certificate", enabled);

export type PixabayLanguage = "en" | "zh";
export const readPixabayLanguage = (): PixabayLanguage => read("pixabay-language") === "zh" ? "zh" : "en";
export const savePixabayLanguage = (language: PixabayLanguage) => save("pixabay-language", language);

export function pixabayHome(site: PortalSite, language: PixabayLanguage): PortalSite {
  if (site.id !== "pixabay") return site;
  return { ...site, url: language === "zh" ? "https://pixabay.com/zh/" : "https://pixabay.com/" };
}

export function fuzzyIncludes(text: string, query: string) {
  const source = text.normalize("NFKC").toLocaleLowerCase();
  let offset = 0;
  for (const character of query.normalize("NFKC").toLocaleLowerCase().replace(/\s/g, "")) {
    const index = source.indexOf(character, offset);
    if (index < 0) return false;
    offset = index + character.length;
  }
  return true;
}
