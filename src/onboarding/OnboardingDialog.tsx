// 职责：在 ClipEX 主窗口呈现三步新手引导，不阻塞可选依赖探测。
// 输入：持久化设置、原生目录选择器、后端校验与既有挂载逻辑。
// 输出：引导偏好、完成或跳过动作及进入同步设置的回调。
import { ArrowRight } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorText, pickRootFolder } from "../api/ipc";
import type { AppSettings } from "../types/generated/AppSettings";
import type { OnboardingEnvironment } from "../types/generated/OnboardingEnvironment";
import type { OnboardingPreferences } from "../types/generated/OnboardingPreferences";
import { directoryName, finishLibrary, previewDirectory, type LocalDirectory, type OnboardingChoice } from "./flow";
import { completeOnboarding, createOnboardingDirectory, probeOnboardingEnvironment, validateOnboardingDirectory } from "./ipc";
import { ChoiceCards, EnvironmentStatus, PreferenceFields } from "./OnboardingPanels";
const primary = "rounded-md bg-sky-600 px-4 py-2 font-medium text-white hover:bg-sky-500 disabled:cursor-not-allowed disabled:opacity-40";
const secondary = "rounded-md border border-white/10 px-3 py-2 text-zinc-200 hover:bg-white/5 disabled:opacity-40";
const field = "min-w-0 rounded-md border border-white/10 bg-[#171b22] px-3 py-2 text-zinc-100 outline-none focus:border-sky-400/70 read-only:text-zinc-400";

type Props = {
  settings: AppSettings | null;
  readError: string;
  onReload: () => void;
  mount: (path: string) => Promise<string>;
  onDismiss: (rootId?: string) => void;
  onSync: () => void;
};

export function OnboardingDialog({ settings, readError, onReload, mount, onDismiss, onSync }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const running = useRef(false);
  const progress = useRef({ createdPath: null as string | null });
  const [choice, setChoice] = useState<OnboardingChoice>("existing");
  const [step, setStep] = useState(1);
  const [existingPath, setExistingPath] = useState("");
  const [parent, setParent] = useState("");
  const [name, setName] = useState("ClipEX_Assets");
  const [destination, setDestination] = useState("");
  const [directory, setDirectory] = useState<LocalDirectory | null>(null);
  const [draft, setDraft] = useState<OnboardingPreferences | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [environment, setEnvironment] = useState<OnboardingEnvironment | "unknown" | null>(null);
  const [probeRequested, setProbeRequested] = useState(false);
  const preferences = draft ?? (settings && {
    close_to_tray: settings.close_to_tray,
    ignore_sidecar_files: settings.ignore_sidecar_files,
  });
  const isNew = choice === "new";

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  useLayoutEffect(() => { heading.current?.focus(); }, [step]);
  useEffect(() => {
    if (!probeRequested) return;
    let live = true;
    void probeOnboardingEnvironment().then((result) => {
      if (live) setEnvironment(result);
    }).catch(() => { if (live) setEnvironment("unknown"); });
    return () => { live = false; };
  }, [probeRequested]);

  async function attempt(label: string, action: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setError("");
    try { await action(); }
    catch (cause) { setError(`${label}失败：${errorText(cause)}`); }
    finally { running.current = false; setBusy(false); }
  }

  function choose(next: OnboardingChoice) {
    setChoice(next);
    setError("");
  }

  function back() {
    setError("");
    setStep(step - 1);
  }

  function pick() {
    return attempt("选择目录", async () => {
      const path = await pickRootFolder();
      if (!path) return;
      if (isNew) setParent(path);
      else setExistingPath(await validateOnboardingDirectory(path, null));
    });
  }

  function validate() {
    return attempt("校验目录", async () => {
      const path = isNew ? parent.trim() : existingPath;
      if (!path) throw new Error(isNew ? "请选择或填写存放位置。" : "请选择素材文件夹。");
      if (isNew && !name.trim()) throw new Error("请输入目录名称。");
      const confirmed = await validateOnboardingDirectory(path, isNew ? name : null);
      setDirectory({ path: isNew ? path : confirmed, name: isNew ? name : null });
      setDestination(confirmed);
      setStep(3);
    });
  }

  function finish() {
    if (!directory || !preferences) return;
    void attempt("开始使用", async () => {
      const rootId = await finishLibrary(directory, preferences, progress.current,
        { create: createOnboardingDirectory, mount, complete: completeOnboarding });
      onDismiss(rootId);
    });
  }

  function skip(sync: boolean) {
    return attempt(sync ? "打开同步配置" : "跳过引导", async () => {
      await completeOnboarding(null);
      if (sync) onSync();
      else onDismiss();
    });
  }

  const title = step === 1 ? "欢迎使用 ClipEX" : step === 2 ? "选择素材目录" : "确认设置";
  return (
    <dialog ref={dialog} aria-labelledby="onboarding-title" data-onboarding data-onboarding-step={step}
      onCancel={(event) => event.preventDefault()}
      className="fixed inset-0 m-auto max-h-[calc(100vh-2rem)] w-[min(42rem,calc(100vw-2rem))] overflow-y-auto rounded-xl border border-slate-600/65 bg-[#222731] p-0 text-sm text-slate-200 shadow-2xl backdrop:bg-[#0e1118]/75">
      <header className="relative border-b border-white/10 px-5 py-5 pr-36 sm:pl-7">
        <p className="mb-1 text-xs font-medium text-sky-300">新手引导 · 第 {step} 步，共 3 步</p>
        <h1 ref={heading} tabIndex={-1} id="onboarding-title" className="text-xl font-semibold text-slate-50 outline-none">{title}</h1>
        <button type="button" className="absolute right-5 top-4 rounded px-2 py-2 text-slate-400 hover:text-slate-100 disabled:opacity-40"
          data-onboarding-skip disabled={busy} onClick={() => void skip(false)}>先逛逛 / 跳过</button>
      </header>
      <div className="space-y-4 px-5 py-4 sm:px-7">
        {step === 1 && <ChoiceCards choice={choice} disabled={busy} onChange={choose} />}
        {step === 2 && <fieldset disabled={busy} className="space-y-3">
          <legend className="mb-2 text-slate-300">{isNew ? "完成引导后才会创建空目录。" : "挂载不会移动、复制或修改素材原件。"}</legend>
          <div>
            <label htmlFor="onboarding-path" className="mb-1.5 block">{isNew ? "存放位置（父目录）" : "已有素材文件夹"}</label>
            <div className="flex gap-2">
              <input id="onboarding-path" data-onboarding-path readOnly={!isNew} value={isNew ? parent : existingPath}
                placeholder={isNew ? "选择或输入绝对路径" : "尚未选择"} className={`${field} flex-1`}
                onChange={(event) => { setParent(event.currentTarget.value); setError(""); }} />
              <button type="button" data-onboarding-pick className={secondary} onClick={() => void pick()}>{isNew ? "更改位置" : "选择文件夹…"}</button>
            </div>
          </div>
          <label className="block space-y-1.5">
            {isNew ? "新目录名称" : "素材库名称（自动读取）"}
            <input data-onboarding-name readOnly={!isNew} value={isNew ? name : directoryName(existingPath)}
              className={`${field} block w-full`} onChange={(event) => { setName(event.currentTarget.value); setError(""); }} />
          </label>
          {isNew && <p className="break-all text-xs text-slate-400">完整路径：<span className="text-slate-200">{previewDirectory(parent, name) || "待填写"}</span></p>}
        </fieldset>}
        {step === 3 && <>
          <p className="break-all text-slate-300">素材目录：<span className="text-slate-100">{destination}</span></p>
          {preferences ? <PreferenceFields value={preferences} disabled={busy} onChange={setDraft} /> : readError ? <div role="alert" className="flex flex-wrap items-center gap-2 text-red-300">
            <span>读取偏好设置失败：{readError}</span><button type="button" className={secondary} onClick={onReload}>重试</button>
          </div> : <p role="status" className="text-slate-400">正在读取偏好设置…</p>}
          <p className="rounded-md bg-sky-950/40 p-2.5 text-xs leading-relaxed text-sky-200">
            悬停预览 · 空格快看 · 多选直拖剪辑软件 · Ctrl+Z 可逆撤销
          </p>
        </>}
        {step === 2 && <EnvironmentStatus value={environment} />}
        {error && <p role="alert" className="break-words rounded-md bg-red-950/60 p-2.5 text-red-200">{error}</p>}
        {!!error && !!progress.current.createdPath && <p className="text-xs text-slate-400">空目录已创建，重试会复用该目录。</p>}
      </div>
      <footer className="flex flex-wrap items-center justify-end gap-2 border-t border-white/10 px-5 py-4 sm:px-7" aria-busy={busy}>
        {step > 1 && <button type="button" className={secondary} data-onboarding-back disabled={busy || !!progress.current.createdPath} onClick={back}>上一步</button>}
        {step === 1 && choice === "rclone" ? <button type="button" className={primary} data-onboarding-sync disabled={busy}
          onClick={() => void skip(true)}>前往同步配置</button> : step < 3 ?
          <button type="button" className={`${primary} flex items-center gap-1.5`} data-onboarding-next
            disabled={busy} onClick={() => {
              if (step === 1) { setProbeRequested(true); setStep(2); }
              else void validate();
            }}>
            下一步 <ArrowRight size={15} aria-hidden="true" />
          </button> : <button type="button" className={primary} data-onboarding-finish disabled={busy || !preferences} onClick={finish}>
            开始扫描并进入 ClipEX
          </button>}
      </footer>
    </dialog>
  );
}
