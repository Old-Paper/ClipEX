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

const BUTTON = "rounded border border-white/10 px-2.5 py-1.5 hover:bg-white/10 disabled:opacity-35";
const FIELD = "min-w-0 rounded border border-white/15 bg-[#171b1c] px-2 py-1.5";
const SECTION = "grid gap-2.5 rounded-lg border border-white/10 bg-white/[0.02] p-3";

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
      className="fixed inset-0 m-auto max-h-[86vh] w-[min(40rem,94vw)] overflow-y-auto rounded-xl border border-white/15 bg-[#202526] p-0 text-xs text-zinc-200 shadow-2xl backdrop:bg-black/60">
      <header className="sticky top-0 z-10 flex items-center justify-between border-b border-white/10 bg-[#202526] px-4 py-3">
        <h2 id="portal-settings-title" className="text-base font-semibold">浏览器设置</h2>
        <button type="button" autoFocus aria-label="关闭浏览器设置" title="关闭（Esc）" onClick={dismiss} className={BUTTON}><X size={14} /></button>
      </header>
      <div className="grid gap-3 p-4">
        <section className={SECTION}>
          <h3 className="font-semibold text-emerald-200">普通下载与归档</h3>
          <label className="flex flex-wrap items-center justify-between gap-2">下载处理模式
            <select data-portal-mode className={FIELD} value={workspace.mode}
              onChange={(event) => workspace.chooseMode(event.currentTarget.value === "silent" ? "silent" : "archive")}>
              <option value="archive">下载后归档</option><option value="silent">静默直存</option>
            </select>
          </label>
          <label className="flex items-center gap-2"><input type="checkbox" data-portal-web-tags checked={workspace.includeWebTags}
            onChange={(event) => workspace.chooseWebTags(event.currentTarget.checked)} />附上网页标签</label>
          <label className="flex items-center gap-2"><input type="checkbox" data-portal-certificates checked={workspace.includeCertificate}
            onChange={(event) => workspace.chooseCertificate(event.currentTarget.checked)} />有证书时随素材保存</label>
          <label className="flex items-center justify-between gap-2">Pixabay 新标签语言
            <select data-portal-pixabay-language value={workspace.pixabayLanguage} className={FIELD}
              onChange={(event) => workspace.choosePixabayLanguage(event.currentTarget.value === "zh" ? "zh" : "en")}>
              <option value="en">English</option><option value="zh">中文</option>
            </select>
          </label>
          <details><summary data-portal-default-destination className="cursor-pointer py-1">各类最近归档目录</summary>
            <PortalFilingControls key={lib.scopeEpoch} workspace={workspace} roots={lib.roots} />
          </details>
          <button type="button" data-portal-open-drawer className={BUTTON} onClick={() => { dismiss(); openQueue(); }}>
            打开归档队列（{workspace.view.queue.length}）
          </button>
        </section>
        <section className={SECTION}>
          <h3 className="font-semibold text-emerald-200">本站素材直下与嗅探保存目录</h3>
          <p className="text-zinc-400">优先使用在本地库选中的子目录，否则使用本库默认目录；未设默认时使用库根。设置不影响普通归档。</p>
          {root ? <details key={root.root_id}>
            <summary className="cursor-pointer break-all py-1">本库默认：{selected ? destinationName(lib.roots, selected) : "未设置"}</summary>
            <PortalDestinationPicker roots={[root]} selected={selected}
              onChoose={(dest) => { if (lib.readScope().activeRootId === dest.root_id) workspace.setDirectDefault(dest.root_id, dest.rel_dir); }}
              onCreate={() => { void lib.refreshFolders().catch((error: unknown) => notify(errorText(error), "error")); }} />
            <button type="button" className={`${BUTTON} mt-2`} disabled={!selected}
              onClick={() => workspace.setDirectDefault(root.root_id, null)}>清除本库默认目录</button>
          </details> : <p>请先选择本地素材库。</p>}
        </section>
        <SiteSettings workspace={workspace} />
        <section className={SECTION}>
          <h3 className="font-semibold text-emerald-200">页面与工作区</h3>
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
      <h3 className="font-semibold text-emerald-200">常用站点</h3>
      <ul className="grid gap-1">
        {workspace.siteCatalog.map((site, index, sites) => (
          <li key={site.id} className="flex items-center gap-1">
            <span className="min-w-0 flex-1 truncate" title={site.url}>{site.name}</span>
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
        <button type="submit" data-portal-add-site disabled={busy || workspace.customSites.length >= MAX_CUSTOM_SITES} className={BUTTON}>添加</button>
      </form>
      {error && <p role="alert" className="text-red-200">{error}</p>}
      <button type="button" className={`${BUTTON} justify-self-start`} onClick={workspace.resetSites}>恢复预设站点</button>
    </section>
  );
}
