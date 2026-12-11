// 职责：在单选检查器中编辑版权来源、管理授权证书与复制本地草稿。
// 输入：当前素材 ID、显示文件名及版权 IPC 的保存回执。
// 输出：独立版权卡、显式打开来源网页及用户触发的系统剪贴板操作。
import { isCurrentScope, type ScopeReader } from "../lib/workspaceTabs";
import { notify } from "../lib/notice";
import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { openAssetSourceUrl } from "../api/ipc";
import { useAssetRights, type RightsSource } from "../hooks/useAssetRights";
import {
  buildDisputeTemplate, CERTIFICATE_MAX_BYTES, decodeCertificateFile,
  isSavedHttpUrl, REFERENCE_WARNING, SOURCE_PLATFORMS, validateCertificateFile,
} from "../lib/rightsTemplates";
import { RightsStatusMenu } from "./RightsStatusMenu";

const SOURCE_FIELDS = [
  { key: "source_platform", label: "来源平台", marker: "platform" },
  { key: "author_name", label: "作者 / 发布者", marker: "author" },
  { key: "license_label", label: "协议名称", marker: "title" },
  { key: "source_asset_id", label: "平台素材 ID", marker: "platform-asset-id" },
  { key: "source_url", label: "原网页 URL", marker: "url" },
] as const;

const INPUT = "mt-1 block w-full min-w-0 rounded-ctl border border-line-strong bg-ink-0 px-2 py-1 text-[11px] text-zinc-200 outline-none transition-[border-color,box-shadow] hover:border-line-hover focus:border-sky-400/60 focus:shadow-[0_0_0_3px_var(--color-accent-soft)] disabled:opacity-50";
const BUTTON = "min-h-7 rounded-ctl border border-line-strong bg-white/[0.03] px-2.5 text-[11px] text-zinc-200 enabled:hover:border-line-hover enabled:hover:bg-white/[0.06] enabled:active:scale-[.97] disabled:cursor-not-allowed disabled:opacity-40";
const LABEL = "block text-fg-muted";

function retainSpace(event: KeyboardEvent<HTMLElement>) {
  const tag = (event.target as HTMLElement).tagName;
  if ((event.code === "Space" || event.key === " ") && (tag === "BUTTON" || tag === "SUMMARY")) {
    event.stopPropagation();
  }
}

function dateInputValue(value: number | null): string {
  if (value === null) return "";
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "" : date.toISOString().split("T")[0];
}

const utcTime = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short", timeZone: "UTC" });

function formatSavedAt(value: number | null | undefined): string {
  if (value == null || Number.isNaN(new Date(value).getTime())) return "";
  return `${utcTime.format(value)} UTC`;
}

export function InspectorRightsCard({ id, scopeEpoch, readScope }: {
  id: string; fileName: string; scopeEpoch: number; readScope: ScopeReader;
}) {
  const { view, source, loadError, retryLoad, pending, saveIssue, change, saveField, saveCertificate } = useAssetRights(id, scopeEpoch, readScope);
  const record = view?.record;
  const rule = view?.rights_rule;
  const listId = useId();
  const [certificateDraft, setCertificateDraft] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [actionIssue, setActionIssue] = useState("");
  const [copyFeedback, setCopyFeedback] = useState("");
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const visible = () => mounted.current && isCurrentScope(readScope, scopeEpoch);
  const savedCertificate = record?.certificate_text ?? "";
  const shownCertificate = certificateDraft ?? savedCertificate;
  const savedAt = formatSavedAt(record?.certificate_saved_at);
  const certificateBusy = importing || pending;
  const dispute = rule && buildDisputeTemplate({
    ...(record ?? source), certificate_text: savedCertificate,
  }, rule.effective_badge);
  const attribution = rule?.attribution_line;
  const canOpen = !pending && source.source_url === record?.source_url && isSavedHttpUrl(source.source_url);

  function saveInput<K extends keyof RightsSource>(key: K, value: RightsSource[K]) {
    change(key, value);
    saveField(key);
    setActionIssue("");
    setCopyFeedback("");
  }

  function commitCertificate(text: string) {
    if (visible()) { setActionIssue(""); setCopyFeedback(""); }
    if (new TextEncoder().encode(text).byteLength > CERTIFICATE_MAX_BYTES) {
      const message = "授权证书不能超过 256 KiB。";
      if (visible()) setActionIssue(message);
      else notify(message, "error");
      return;
    }
    if (visible()) setCertificateDraft(text);
    saveCertificate(text);
  }

  async function importCertificate(file: File) {
    setImporting(true);
    setActionIssue("");
    try {
      validateCertificateFile(file.name, file.size);
      const bytes = await file.arrayBuffer();
      commitCertificate(decodeCertificateFile(file.name, bytes));
    } catch (error) {
      const message = error instanceof Error ? error.message : "无法读取授权证书，请重试。";
      if (visible()) setActionIssue(message);
      else notify(message, "error");
    } finally {
      if (visible()) setImporting(false);
    }
  }

  async function copy(text: string, message: string) {
    setActionIssue("");
    setCopyFeedback("");
    try {
      await navigator.clipboard.writeText(text);
      setCopyFeedback(message);
    } catch {
      setActionIssue("无法写入剪贴板，请重试。");
    }
  }

  return (
    <section aria-label="版权与来源" data-testid="rights-card" aria-busy={pending || importing || (!rule && !loadError)} onKeyDown={retainSpace}
      className="mt-3 space-y-2.5 border-t border-line pt-3 text-[11px] text-zinc-300">
      <h4 className="font-medium tracking-wide text-fg-faint">版权与来源</h4>
      {!rule ? (
        loadError ? <p role="alert">无法读取版权信息。 <button type="button" className={BUTTON} onClick={retryLoad}>重试</button></p>
          : <p role="status" className="text-fg-faint">正在读取版权信息…</p>
      ) : (
        <>
          <RightsStatusMenu rule={rule} manualStatus={source.license_status} onChoose={(status) => saveInput("license_status", status)} />
          <div className="space-y-1.5 rounded-card border border-line bg-ink-2/60 p-2">
            <h5 className="font-medium text-zinc-300">使用规则</h5>
            <p data-testid="rights-usage-rule" className="break-words text-zinc-300">{rule.usage_rule}</p>
            {rule.certificate_recommended && (
              <p data-testid="rights-certificate-recommended" className="text-amber-200">建议保存原始授权证书，便于日后核验或申诉。</p>
            )}
            {attribution && (
              <div className="space-y-1">
                <p data-testid="rights-attribution" className="whitespace-pre-wrap break-words text-zinc-300">{attribution}</p>
                <button type="button" data-testid="rights-copy-credit" className={BUTTON}
                  disabled={pending || !!saveIssue} onClick={() => void copy(attribution, "已复制简介署名")}>复制简介署名 (Credit)</button>
              </div>
            )}
          </div>
          {SOURCE_FIELDS.map(({ key, label, marker }) => (
            <label key={key} className={LABEL}>
              {label}
              <input className={INPUT} data-testid={`rights-${marker}`} type="text" value={source[key]}
                list={key === "source_platform" ? listId : undefined} inputMode={key === "source_url" ? "url" : undefined}
                onChange={(event) => { change(key, event.currentTarget.value); setCopyFeedback(""); }}
                onBlur={() => saveField(key)} onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur(); }} />
            </label>
          ))}
          <datalist id={listId}>{SOURCE_PLATFORMS.map((platform) => <option key={platform} value={platform} />)}</datalist>
          {canOpen && <button type="button" data-testid="rights-open-url" className={BUTTON}
            onClick={() => {
              setActionIssue("");
              void openAssetSourceUrl(id).catch(() => setActionIssue("无法打开已保存的原网页。"));
            }}>打开原网页</button>}
          <label className={LABEL}>
            下载日期
            <input type="date" min="1970-01-01" className={INPUT} data-testid="rights-date"
              value={dateInputValue(source.downloaded_at)}
              onChange={(event) => {
                const { value, valueAsNumber } = event.currentTarget;
                if (!value || (Number.isFinite(valueAsNumber) && valueAsNumber >= 0)) {
                  change("downloaded_at", value ? valueAsNumber : null);
                }
              }} onBlur={() => saveField("downloaded_at")} />
          </label>
          <details data-testid="rights-certificate-details" className="border-t border-line pt-2.5">
            <summary className="cursor-pointer select-none text-zinc-300 marker:text-fg-faint hover:text-zinc-100" data-testid="rights-certificate-status">
              授权证书 · {savedCertificate === "" ? "未保存" : `已保存${savedAt ? ` · ${savedAt}` : ""}`}
            </summary>
            <label className={`mt-2 ${LABEL}`}>
              授权证书正文（纯文本）
              <textarea rows={4} className={`${INPUT} resize-y selectable-text`} data-testid="rights-certificate-text" disabled={certificateBusy}
                value={shownCertificate} onChange={(event) => setCertificateDraft(event.currentTarget.value)} />
            </label>
            <label className={`mt-2 ${LABEL}`}>
              导入 .txt（UTF-8，最多 256 KiB）
              <input type="file" accept=".txt,text/plain" className={`${INPUT} text-[10px]`} data-testid="rights-certificate-file"
                disabled={certificateBusy} onChange={(event) => {
                  const file = event.currentTarget.files?.[0];
                  event.currentTarget.value = "";
                  if (file) void importCertificate(file);
                }} />
            </label>
            <div className="mt-2 flex flex-wrap gap-1.5">
              <button type="button" data-testid="rights-save-certificate" className={BUTTON}
                disabled={certificateBusy || shownCertificate === savedCertificate} onClick={() => commitCertificate(shownCertificate)}>保存证书</button>
              <button type="button" data-testid="rights-clear-certificate" className={BUTTON}
                disabled={certificateBusy || (savedCertificate === "" && shownCertificate === "")} onClick={() => commitCertificate("")}>清空证书</button>
            </div>
          </details>
          <div className="space-y-1.5 border-t border-line pt-2.5">
            <div className="flex flex-wrap gap-1.5">
              <button type="button" data-testid="rights-copy-certificate" className={BUTTON}
                disabled={!savedCertificate.trim() || certificateBusy} onClick={() => void copy(savedCertificate, "已复制证书原文")}>复制证书原文</button>
              <button type="button" data-testid="rights-copy-dispute" className={BUTTON}
                disabled={!dispute || pending || !!saveIssue} onClick={() => { if (dispute) void copy(dispute.text, "已复制申诉文案"); }}>复制 YT Content ID 申诉</button>
            </div>
            {rule.effective_badge === "non_commercial" && <p data-testid="rights-reference" className="text-rose-300">{REFERENCE_WARNING}</p>}
            {dispute?.warning && <p data-testid="rights-unverified" className="text-amber-200">{dispute.warning}</p>}
            {dispute && <p data-testid="rights-dispute-length" className="tabular-nums text-fg-muted">申诉文案：{dispute.characters} 字符</p>}
            {dispute?.overLimit && <p data-testid="rights-over-limit" className="text-amber-200">超过 2000 字符；请粘贴后手动精简。</p>}
            <p className="text-fg-faint">仅复制到剪贴板，不会提交；请在外发前核对。</p>
          </div>
          {pending && <p role="status" className="text-fg-muted">正在保存版权信息…</p>}
          {copyFeedback && <p role="status" data-testid="rights-copy-feedback" className="text-emerald-300/90">{copyFeedback}</p>}
          {(actionIssue || saveIssue) && <p role="alert" data-testid="rights-error" className="break-words text-rose-300">{actionIssue || saveIssue}</p>}
        </>
      )}
    </section>
  );
}
