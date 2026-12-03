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
  return isRecord(site) && typeof site.id === "string" && /^custom-[a-zA-Z0-9_-]{1,57}$/.test(site.id)
    && typeof site.name === "string" && site.name.trim().length > 0 && typeof site.url === "string";
}

export function bookmark(site: PortalSite): PortalSite | null {
  try {
    const url = new URL(site.url);
    if (url.protocol !== "https:" || url.username || url.password) return null;
    url.search = "";
    url.hash = "";
    return { ...site, url: url.href };
  } catch { return null; }
}

export function readCustomSites(): PortalSite[] {
  const sites = read("sites");
  return Array.isArray(sites) ? sites.filter(isCustomSite).flatMap((site) => bookmark(site) ?? []).slice(0, MAX_CUSTOM_SITES) : [];
}

export const saveCustomSites = (sites: PortalSite[]) => save("sites", sites.flatMap((site) => bookmark(site) ?? []));

function siteIds(value: unknown) {
  if (!Array.isArray(value)) return [];
  return [...new Set(value.filter((id): id is string => typeof id === "string" && id.length > 0 && id.length <= 64))]
    .slice(0, MAX_CUSTOM_SITES + 9);
}

export function readSitesOrder(): string[] {
  const order = read("site-order");
  return siteIds(order ?? read("open-tabs"));
}

export const saveSitesOrder = (ids: string[]) => save("site-order", ids);
export const readHiddenSites = () => siteIds(read("hidden-sites"));
export const saveHiddenSites = (ids: string[]) => save("hidden-sites", ids);

export function orderSites(catalog: PortalSite[], order: string[], hidden: string[]) {
  const ranked = new Map(catalog.map((site) => [site.id, site]));
  const ordered = [];
  for (const id of order) {
    const site = ranked.get(id);
    if (site) ordered.push(site);
    ranked.delete(id);
  }
  return [...ordered, ...ranked.values()].filter(({ id }) => !hidden.includes(id));
}

export function readDirectDefaults(): Record<string, string> {
  const stored = read("direct-defaults");
  if (!isRecord(stored)) return {};
  return Object.fromEntries(Object.entries(stored).filter((pair): pair is [string, string] =>
    typeof pair[1] === "string" && pair[1].length <= 4096));
}

export const saveDirectDefaults = (values: Record<string, string>) => save("direct-defaults", values);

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
