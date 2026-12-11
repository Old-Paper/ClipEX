// 职责：编辑单条下载的安全文件名、目录与版权元数据并提交归档。
// 输入：Rust 整理的下载摘要、全局标签、当前挂载库和默认目标。
// 输出：类型化归档请求或按下载 ID 丢弃；不会打开文件或访问任意路径。
import { useState, type KeyboardEvent } from "react";
import { ChevronDown, FileCheck2, Folder, Trash2 } from "lucide-react";
import { errorText } from "../api/ipc";
import type { LicenseStatus } from "../types/generated/LicenseStatus";
import type { PortalArchiveRequest } from "../types/generated/PortalArchiveRequest";
import type { PortalDestination } from "../types/generated/PortalDestination";
import type { PortalDownloadView } from "../types/generated/PortalDownloadView";
import type { RootInfo } from "../types/generated/RootInfo";
import { downloadTags, tagKey } from "./downloadTagDraft";
import { destinationName, PortalDestinationPicker } from "./PortalDestinationPicker";
import { KIND_NAMES } from "./PortalFilingControls";
import { fuzzyIncludes } from "./preferences";

const FIELD = "h-7 min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2 text-zinc-200 outline-none hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)]";
const LICENSES: Record<LicenseStatus, string> = {
  unverified: "未核验", royalty_free: "免版税", attribution_required: "须署名", reference_only: "仅供参考",
};
type RoutedDestination = { destination: PortalDestination; route: "remembered" | "inbox" };

export function PortalDownloadCard({ item, roots, fallback, knownTags, includeWebTags, includeCertificate, busy, onArchive, onDiscard, onCreate }: {
  item: PortalDownloadView;
  roots: RootInfo[];
  fallback: RoutedDestination | null;
  knownTags: string[];
  busy: boolean;
  includeWebTags: boolean;
  includeCertificate: boolean;
  onArchive: (request: PortalArchiveRequest, remember: boolean) => Promise<void>;
  onDiscard: () => Promise<void>;
  onCreate: () => void;
}) {
  const [stem, setStem] = useState(item.stem);
  const [destinationOverride, setDestination] = useState<PortalDestination | null>(null);
  const [picking, setPicking] = useState(false);
  const [addedTags, setAddedTags] = useState<string[]>([]);
  const [removedTags, setRemovedTags] = useState<string[]>([]);
  const tags = downloadTags(includeWebTags ? item.tags : [], addedTags, removedTags);
  const [draftTag, setDraftTag] = useState("");
  const [authorDraft, setAuthor] = useState<string | null>(null);
  const author = authorDraft ?? item.author_name ?? "";
  const [license, setLicense] = useState(item.license_status);
  const [licenseLabel, setLicenseLabel] = useState(item.license_label ?? "");
  const [error, setError] = useState<string | null>(null);
  const explicit = roots.some(({ root_id }) => root_id === destinationOverride?.root_id) ? destinationOverride : null;
  const destination = explicit ?? fallback?.destination ?? null;
  const route = explicit ? "explicit" : fallback?.route;
  const suggestions = [...new Set([...item.tags, ...knownTags])]
    .filter((tag) => !tags.includes(tag) && (draftTag.trim() ? fuzzyIncludes(tag, draftTag) : item.tags.includes(tag)))
    .slice(0, 8);

  function addTag(tag: string) {
    const next = tag.trim();
    const key = tagKey(next);
    if (next && !tags.some((tag) => tagKey(tag) === key) && tags.length < 30) {
      setAddedTags([...addedTags, next]);
      setRemovedTags(removedTags.filter((tag) => tagKey(tag) !== key));
    }
    setDraftTag("");
  }

  function submitTag(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    addTag(draftTag);
  }

  async function act(mode: "archive" | "discard") {
    if (busy) return;
    setError(null);
    try {
      if (mode === "discard") await onDiscard();
      else if (destination) await onArchive({ id: item.id, stem: stem.trim(), destination, tags,
        author_name: author.trim(), license_status: license, license_label: licenseLabel.trim() }, !!explicit);
    } catch (cause) { setError(errorText(cause)); }
  }

  return (
    <article data-portal-download={item.id} data-portal-kind={item.content_kind} className="grid gap-2 rounded-card border border-line bg-ink-2 p-3 transition-colors duration-150 ease-out-quint hover:border-line-strong">
      <div className="flex flex-wrap items-center justify-between gap-1 text-[11px] text-fg-muted">
        <span className="min-w-0 truncate">{[KIND_NAMES[item.content_kind], item.source_platform, LICENSES[license]].filter(Boolean).join(" · ")}</span>
        <span data-portal-certificate={item.has_certificate ? (includeCertificate ? "attached" : "excluded") : "missing"}
          className={`flex shrink-0 items-center gap-1 ${item.has_certificate && includeCertificate ? "text-emerald-300" : "text-fg-faint"}`}>
          {item.has_certificate && <FileCheck2 size={12} aria-hidden="true" />}
          {item.has_certificate ? (includeCertificate ? "已预附证书" : "证书不随素材保存") : "暂无证书"}
        </span>
      </div>
      <div className="flex items-center gap-1.5">
        <input data-portal-stem aria-label="文件名（不含扩展名）" value={stem} maxLength={160}
          onChange={(event) => setStem(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || !destination || !stem.trim()) return;
            event.preventDefault();
            void act("archive");
          }}
          className={`${FIELD} flex-1`} />
        <span aria-label="固定扩展名" className="max-w-20 shrink-0 truncate font-mono text-[11px] text-fg-faint">{item.extension}</span>
      </div>
      <button type="button" data-portal-destination aria-expanded={picking} title={destinationName(roots, destination)}
        onClick={() => setPicking((value) => !value)} className="flex h-7 min-w-0 items-center gap-1.5 rounded-ctl border border-line bg-white/[0.03] px-2 text-left text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] aria-expanded:border-sky-400/40 aria-expanded:bg-accent-soft">
        <Folder size={13} className="shrink-0 text-sky-300" aria-hidden="true" />
        <span className="min-w-0 flex-1 truncate">{destinationName(roots, destination)}</span>
        <ChevronDown size={12} aria-hidden="true" className="shrink-0 text-fg-faint" />
      </button>
      {route && <p data-portal-route={route} className="text-[11px] leading-relaxed text-fg-faint">
        {route === "remembered" ? "已选用此类素材的最近目录 · 文件名中按 Enter 即可归档"
          : route === "inbox" ? `首次下载「${KIND_NAMES[item.content_kind]}」· 未选文件夹将存入「未分类」，选择后同类将自动记忆`
            : "归档成功后记住此目录"}
      </p>}
      {picking && <PortalDestinationPicker roots={roots} selected={destination} createParent={route === "inbox" ? "" : undefined} onCreate={onCreate}
        onChoose={(target) => { setDestination(target); setPicking(false); }} />}
      <div className="flex flex-wrap items-center gap-1">
        {tags.map((tag) => (
          <button key={tag} type="button" data-portal-tag={tag} aria-label={`移除标签 ${tag}`} title="点击移除"
            onClick={() => {
              setAddedTags(addedTags.filter((value) => value !== tag));
              setRemovedTags([...removedTags, tag]);
            }}
            className={`h-6 max-w-full truncate rounded-full border px-2 text-[11px] hover:border-red-400/40 hover:text-red-100 ${knownTags.includes(tag) ? "border-sky-400/30 bg-accent-soft text-sky-100" : "border-line-strong bg-white/[0.04] text-zinc-200"}`}>
            {tag} ×
          </button>
        ))}
        <input data-portal-tag-input aria-label="添加标签（回车确认）" value={draftTag} maxLength={80}
          onChange={(event) => setDraftTag(event.target.value)} onKeyDown={submitTag}
          placeholder="输入标签，回车添加" className={`${FIELD} w-full`} />
        {suggestions.map((tag) => (
          <button key={tag} type="button" data-portal-tag-suggestion={tag} aria-label={`添加标签 ${tag}`} onClick={() => addTag(tag)}
            className={`h-6 max-w-full truncate rounded-full border border-dashed border-line-strong px-2 text-[11px] hover:border-line-hover hover:bg-white/[0.05] ${knownTags.includes(tag) ? "text-sky-300" : "text-fg-muted"}`}>
            + {tag}
          </button>
        ))}
      </div>
      <details className="rounded-ctl border border-line px-2.5 py-1.5 open:bg-ink-1/60">
        <summary className="cursor-pointer text-zinc-300 hover:text-zinc-100">版权与来源</summary>
        <div className="mt-2 grid gap-1.5">
          {item.source_asset_id && <p className="break-all text-fg-muted">素材编号：{item.source_asset_id}</p>}
          {item.source_url && <p className="break-all text-fg-muted" title={item.source_url}>来源：{item.source_url}</p>}
          <label className="grid gap-1 text-fg-muted">作者<input data-portal-author value={author} maxLength={180} onChange={(event) => setAuthor(event.target.value)} className={FIELD} /></label>
          <label className="grid gap-1 text-fg-muted">许可状态
            <select value={license} onChange={(event) => setLicense(event.target.value as LicenseStatus)} className={FIELD}>
              {Object.entries(LICENSES).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </select>
          </label>
          <label className="grid gap-1 text-fg-muted">许可名称<input value={licenseLabel} maxLength={180} onChange={(event) => setLicenseLabel(event.target.value)} className={FIELD} /></label>
        </div>
      </details>
      {error && <p role="alert" className="break-all text-red-200">{error}</p>}
      <div className="flex justify-end gap-1.5">
        <button type="button" data-portal-discard disabled={busy} aria-label="丢弃下载" onClick={() => void act("discard")}
          className="flex h-7 items-center gap-1 rounded-ctl px-2.5 text-fg-muted hover:bg-red-500/10 hover:text-red-200 disabled:opacity-40"><Trash2 size={12} aria-hidden="true" />丢弃</button>
        <button type="button" data-portal-archive disabled={busy || !destination || !stem.trim()} onClick={() => void act("archive")}
          className="h-7 rounded-ctl bg-sky-500 px-3 font-medium text-white shadow-[inset_0_1px_0_rgb(255_255_255/.16)] hover:bg-sky-400 active:scale-[.97] disabled:opacity-40 disabled:hover:bg-sky-500">归档此项</button>
      </div>
    </article>
  );
}
