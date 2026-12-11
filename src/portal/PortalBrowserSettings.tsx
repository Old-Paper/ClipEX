// 职责：在原生视口确认隐藏后显示浏览器设置，归档目录与直下目录分别管理。
// 输入：工作区偏好、当前素材库、当前页清空动作与关闭回调。
// 输出：本地偏好更新、常用站点管理、归档队列入口与后台标签挂起。
import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { ChevronDown, ChevronUp, Trash2, X } from "lucide-react";
import { errorText } from "../api/ipc";
import type { Library } from "../hooks/useLibrary";
import { notify } from "../lib/notice";
import { MAX_CUSTOM_SITES } from "./preferences";
import { destinationName, PortalDestinationPicker } from "./PortalDestinationPicker";
import { PortalFilingControls } from "./PortalFilingControls";
import type { PortalWorkspace } from "./usePortalWorkspace";

const BUTTON = "inline-flex h-7 items-center justify-center gap-1 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-zinc-200 hover:border-line-hover hover:bg-white/[0.06] active:scale-[.97] disabled:opacity-35 disabled:hover:border-line-strong disabled:hover:bg-white/[0.03]";
const FIELD = "h-8 min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2.5 text-zinc-200 outline-none hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)]";
const SECTION = "grid gap-2.5 rounded-card border border-line bg-ink-1/60 p-3.5";
const TITLE = "text-[11px] font-medium tracking-wide text-fg-muted";
const SUMMARY = "cursor-pointer py-1 text-zinc-300 hover:text-zinc-100";

export function PortalBrowserSettings({ workspace, lib, close, openQueue, clearPage, clearEnabled }: {
  workspace: PortalWorkspace;
  lib: Library;
  close: () => void;
  openQueue: () => void;
  clearPage: () => void;
  clearEnabled: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);
  const dismiss = () => { dialog.current?.close(); close(); };
  const root = lib.activeRoot;
  const def = root ? workspace.directDefaults[root.root_id] : undefined;
  const selected = root && def !== undefined ? { root_id: root.root_id, rel_dir: def } : null;
  return (
    <dialog ref={dialog} data-portal-browser-settings aria-labelledby="portal-settings-title"
      onCancel={(event) => { event.preventDefault(); dismiss(); }}
      className="fixed inset-0 m-auto max-h-[86vh] w-[min(40rem,94vw)] overflow-y-auto rounded-dialog bg-ink-2 p-0 text-[12px] text-zinc-200 shadow-dialog backdrop:bg-black/60">
      <header className="sticky top-0 z-10 flex items-center justify-between border-b border-line bg-ink-2/90 px-5 py-3 backdrop-blur-md">
        <h2 id="portal-settings-title" className="text-[15px] font-semibold text-zinc-100">浏览器设置</h2>
        <button type="button" autoFocus aria-label="关闭浏览器设置" title="关闭（Esc）" onClick={dismiss}
          className="grid size-7 place-items-center rounded-ctl text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100 active:scale-[.94]"><X size={14} /></button>
      </header>
      <div className="grid gap-3 p-5">
        <section className={SECTION}>
          <h3 className={TITLE}>普通下载与归档</h3>
          <label className="flex flex-wrap items-center justify-between gap-2">下载处理模式
            <select data-portal-mode className={FIELD} value={workspace.mode}
              onChange={(event) => workspace.chooseMode(event.currentTarget.value === "silent" ? "silent" : "archive")}>
              <option value="archive">下载后归档</option><option value="silent">静默直存</option>
            </select>
          </label>
          <label className="flex items-center gap-2"><input type="checkbox" data-portal-web-tags checked={workspace.includeWebTags} className="accent-sky-500"
            onChange={(event) => workspace.chooseWebTags(event.currentTarget.checked)} />附上网页标签</label>
          <label className="flex items-center gap-2"><input type="checkbox" data-portal-certificates checked={workspace.includeCertificate} className="accent-sky-500"
            onChange={(event) => workspace.chooseCertificate(event.currentTarget.checked)} />有证书时随素材保存</label>
          <label className="flex items-center justify-between gap-2">Pixabay 新标签语言
            <select data-portal-pixabay-language value={workspace.pixabayLanguage} className={FIELD}
              onChange={(event) => workspace.choosePixabayLanguage(event.currentTarget.value === "zh" ? "zh" : "en")}>
              <option value="en">English</option><option value="zh">中文</option>
            </select>
          </label>
          <details><summary data-portal-default-destination className={SUMMARY}>各类最近归档目录</summary>
            <PortalFilingControls key={lib.scopeEpoch} workspace={workspace} roots={lib.roots} />
          </details>
          <button type="button" data-portal-open-drawer className={BUTTON} onClick={() => { dismiss(); openQueue(); }}>
            打开归档队列（{workspace.view.queue.length}）
          </button>
        </section>
        <section className={SECTION}>
          <h3 className={TITLE}>本站素材直下与嗅探保存目录</h3>
          <p className="leading-relaxed text-fg-muted">优先使用在本地库选中的子目录，否则使用本库默认目录；未设默认时使用库根。设置不影响普通归档。</p>
          {root ? <details key={root.root_id}>
            <summary className={`${SUMMARY} break-all`}>本库默认：{selected ? destinationName(lib.roots, selected) : "未设置"}</summary>
            <PortalDestinationPicker roots={[root]} selected={selected}
              onChoose={(dest) => { if (lib.readScope().activeRootId === dest.root_id) workspace.setDirectDefault(dest.root_id, dest.rel_dir); }}
              onCreate={() => { void lib.refreshFolders().catch((error: unknown) => notify(errorText(error), "error")); }} />
            <button type="button" className={`${BUTTON} mt-2`} disabled={!selected}
              onClick={() => workspace.setDirectDefault(root.root_id, null)}>清除本库默认目录</button>
          </details> : <p className="text-fg-muted">请先选择本地素材库。</p>}
        </section>
        <SiteSettings workspace={workspace} />
        <section className={SECTION}>
          <h3 className={TITLE}>页面与工作区</h3>
          <div className="flex flex-wrap gap-2">
            <button type="button" data-portal-clear-page className={BUTTON} disabled={!clearEnabled} onClick={clearPage}>清空当前页嗅探</button>
            <button type="button" data-portal-suspend-background className={BUTTON} disabled={workspace.busy}
              onClick={workspace.suspendBackground}>立即挂起所有后台网页</button>
            <button type="button" data-portal-leave className={BUTTON} onClick={() => { dismiss(); workspace.leave(); }}>返回本地素材库</button>
          </div>
        </section>
      </div>
    </dialog>
  );
}

function SiteSettings({ workspace }: { workspace: PortalWorkspace }) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const form = event.currentTarget;
    const data = new FormData(form);
    setBusy(true);
    setError(null);
    try {
      await workspace.addSite(String(data.get("site-name") ?? ""), String(data.get("site-url") ?? ""));
      form.reset();
    } catch (cause) { setError(errorText(cause)); }
    finally { setBusy(false); }
  }
  return (
    <section data-portal-site-catalog className={SECTION}>
      <h3 className={TITLE}>常用站点</h3>
      <ul className="grid gap-0.5">
        {workspace.siteCatalog.map((site, index, sites) => (
          <li key={site.id} className="-mx-1.5 flex items-center gap-1 rounded-ctl px-1.5 py-0.5 hover:bg-white/[0.03]">
            <span className="min-w-0 flex-1 truncate text-zinc-200" title={site.url}>{site.name}</span>
            <button type="button" aria-label={`上移 ${site.name}`} disabled={index === 0} className={BUTTON}
              onClick={() => workspace.moveSite(site.id, -1)}><ChevronUp size={13} /></button>
            <button type="button" aria-label={`下移 ${site.name}`} disabled={index === sites.length - 1} className={BUTTON}
              onClick={() => workspace.moveSite(site.id, 1)}><ChevronDown size={13} /></button>
            <button type="button" data-portal-remove-site={site.id} aria-label={`移除 ${site.name}`} className={BUTTON}
              onClick={() => workspace.removeSite(site.id)}><Trash2 size={13} /></button>
          </li>
        ))}
      </ul>
      <form data-portal-custom-form aria-label="添加素材站" onSubmit={(event) => void add(event)} className="grid gap-1.5 sm:grid-cols-[1fr_2fr_auto]">
        <input name="site-name" aria-label="站点名称" placeholder="站点名称" required maxLength={48} className={FIELD} />
        <input name="site-url" type="url" aria-label="站点 HTTPS 地址" placeholder="https://…" required maxLength={2048} className={FIELD} />
        <button type="submit" data-portal-add-site disabled={busy || workspace.customSites.length >= MAX_CUSTOM_SITES} className={`${BUTTON} self-center`}>添加</button>
      </form>
      {error && <p role="alert" className="text-red-200">{error}</p>}
      <button type="button" className={`${BUTTON} justify-self-start`} onClick={workspace.resetSites}>恢复预设站点</button>
    </section>
  );
}
