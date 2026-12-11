// 职责：展示 AI 数据发送范围并管理显式启用、BYOK 和连接测试。
// 输入：后端脱敏配置、用户输入的端点／模型／一次性密钥。
// 输出：设置回执、掩码、延迟与固定提示，不回显已保存的密钥。
import { useEffect, useState, type FormEvent } from "react";
import type { AiConfigUpdate } from "../types/generated/AiConfigUpdate";
import type { AiConfigView } from "../types/generated/AiConfigView";
import type { AiProviderKind } from "../types/generated/AiProviderKind";
import { AiSetupGuide } from "./AiSetupGuide";
import { AI_BATCH_MAX_SECONDS, AI_BATCH_MIN_SECONDS, AI_DEFAULT_BATCH_INTERVAL_MS, aiBatchIntervalFromSeconds } from "./batchThrottle.mjs";
import { clearAiKey, saveAiConfig, testAiConnection } from "./ipc";
import { AI_COMPATIBLE_MODEL_EXAMPLE, AI_LOCAL_ENDPOINT_EXAMPLE, AI_LOCAL_MODEL_EXAMPLE, AI_PRESETS, AI_PRESET_ORDER, aiConfigIdentityChanged, aiPresetDefaults } from "./presets.mjs";
import { publishAiConfig, refreshAiConfig } from "./runtime";
import { aiErrorText, maskedKeyLabel } from "./uiRules.mjs";
import { btnOutline as button, btnPrimary, card, fieldLabel, field, hint, panel, row, switchInput, tabBody, warnBox } from "../components/settingsUi";

type Draft = Required<Omit<AiConfigUpdate, "api_key" | "batch_interval_ms">> & Pick<AiConfigView, "batch_interval_ms">;
const legacyLabels: Record<AiProviderKind, string> = { gemini: "Gemini", openai: "OpenAI 兼容", local: "自建 / 本机" };
const input = `${field} w-full`;
const fieldBox = "block space-y-1";
const switchRow = `${row} cursor-pointer text-[12px] text-zinc-100`;

function draftFrom({ enabled, preset, provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms }: AiConfigView): Draft {
  return { enabled, preset, provider_kind, base_url, model_id, audio_enabled, disable_thinking, batch_interval_ms };
}

export function AiSettingsTab() {
  const [saved, setSaved] = useState<AiConfigView | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [key, setKey] = useState("");
  const [intervalText, setIntervalText] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const [failure, setFailure] = useState("");
  const [latency, setLatency] = useState<number | null>(null);
  const [work, setWork] = useState<"save" | "clear" | "test" | null>(null);
  const [retry, setRetry] = useState(0);
  const [guideRevision, setGuideRevision] = useState(0);

  useEffect(() => {
    let live = true;
    void refreshAiConfig().then((config) => {
      if (!live) return;
      setSaved(config);
      setDraft(draftFrom(config));
    }, (error) => {
      if (live) setFailure(aiErrorText(error, "无法读取 AI 设置。"));
    });
    return () => { live = false; };
  }, [retry]);

  function resetFeedback() {
    setFailure("");
    setNotice("");
    setLatency(null);
  }

  function patch(update: Partial<Draft>) {
    if (update.batch_interval_ms !== undefined) setIntervalText(null);
    setDraft((current) => current && { ...current, ...update });
    resetFeedback();
  }

  function selectPreset(value: string) {
    if (!saved || !draft) return;
    const preset = AI_PRESET_ORDER.find((entry) => entry === value);
    if (value === (saved.preset ?? "legacy")) patch({ ...draftFrom(saved), enabled: draft.enabled });
    else if (preset) patch(aiPresetDefaults(preset));
    else return;
    setKey("");
  }

  const changedEndpoint = !!(saved && draft && aiConfigIdentityChanged(saved, draft));
  const dirty = !!(saved && draft && (key.trim() || changedEndpoint || saved.enabled !== draft.enabled ||
    saved.audio_enabled !== draft.audio_enabled || saved.disable_thinking !== draft.disable_thinking ||
    saved.model_id !== draft.model_id.trim() || saved.batch_interval_ms !== draft.batch_interval_ms || intervalText !== null));
  const isLocal = draft?.provider_kind === "local";
  const isCustom = draft?.preset === "custom_or_local";
  const isOfficial = draft?.preset != null && !isCustom;
  const hasRetainedKey = !!(saved?.has_api_key && !changedEndpoint);
  const missingKey = !!(draft?.enabled && !isLocal && !hasRetainedKey && !key.trim());
  const batchInterval = intervalText === null ? draft?.batch_interval_ms : aiBatchIntervalFromSeconds(intervalText);
  const canSave = !!(dirty && draft?.base_url.trim() && draft.model_id.trim() && !missingKey && Number.isFinite(batchInterval));
  const showThinking = draft?.preset != null && draft.preset !== "gemini";

  async function run(task: NonNullable<typeof work>) {
    if (!draft || work) return;
    setWork(task);
    resetFeedback();
    try {
      if (task === "test") {
        const result = await testAiConnection();
        setLatency(result.latency_ms);
      } else {
        const config = task === "clear" ? await clearAiKey() : await saveAiConfig({
          ...draft, batch_interval_ms: batchInterval, base_url: draft.base_url.trim(), model_id: draft.model_id.trim(), api_key: key.trim() || null,
        });
        publishAiConfig(config);
        setSaved(config);
        setDraft(draftFrom(config));
        setIntervalText(null);
        setGuideRevision((revision) => revision + 1);
        setNotice(task === "clear" ? "已清除保存的 API 密钥。" : "已保存 AI 设置。");
      }
    } catch (error) {
      setFailure(aiErrorText(error, task === "test" ? "连接测试失败；请检查端点及模型设置。" : "未能保存 AI 设置。"));
    } finally {
      if (task !== "test") setKey("");
      setWork(null);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (canSave) void run("save");
  }

  return (
    <form onSubmit={submit} className={tabBody}>
      <div data-testid="ai-disclosure" className={`${warnBox} space-y-1 text-[12px]`}>
        <p className="font-medium text-amber-100">AI 洞察默认关闭，启用前请确认服务的数据使用政策。</p>
        <p>仅在你点击识别或确认当前库批量识别后，才向所选端点发送缩略图、视频抽帧拼图，或在支持音频时发送最多 25 秒的压缩片段。不会发送完整原件、路径、文件名或手写备注。连接测试仅发送合成样本。</p>
        <p>建议只保存在本机，不会覆盖备注或自动加标签。只有主动使用「AI 语义扩写」才会发送你输入的搜索词；普通搜索不联网。云端服务可能保留请求内容并按其规则计费。</p>
      </div>
      {failure && <p role="alert" data-testid="ai-settings-error" className="text-red-300">{failure}</p>}
      {!draft && (failure ? <button type="button" className={button} onClick={() => { resetFeedback(); setRetry((n) => n + 1); }}>重试</button>
        : <p role="status" className="text-fg-muted">正在读取 AI 设置…</p>)}
      {draft && saved && <fieldset disabled={work !== null} className="min-w-0 space-y-4 disabled:opacity-70">
        <AiSetupGuide key={`${draft.preset ?? "legacy"}:${draft.provider_kind}:${guideRevision}`}
          preset={draft.preset} local={isLocal} hasKey={hasRetainedKey} />
        <label className={`${panel} ${switchRow} font-medium`}>
          <span className="min-w-0">开启 AI 洞察并同意上述发送范围</span>
          <input type="checkbox" data-testid="ai-enabled" checked={draft.enabled} className={switchInput}
            onChange={(event) => patch({ enabled: event.currentTarget.checked })} />
        </label>
        <section className={card}>
          <label className={fieldBox}><span className={fieldLabel}>服务预设</span>
            <select data-testid="ai-provider" value={draft.preset ?? "legacy"} className={input}
              onChange={(event) => selectPreset(event.currentTarget.value)}>
              {saved.preset === null && <option value="legacy">旧版配置 · {legacyLabels[saved.provider_kind]}</option>}
              {AI_PRESET_ORDER.map((preset) => <option key={preset} value={preset}>{AI_PRESETS[preset].label}</option>)}
            </select>
          </label>
          {draft.preset === null && <p className={hint} data-testid="ai-legacy-config">
            已保留旧版服务、端点和模型。可继续使用；选择并保存预设才会替换这些设置。
          </p>}
          {isCustom && <label className={fieldBox}><span className={fieldLabel}>连接方式</span>
            <select data-testid="ai-custom-kind" value={draft.provider_kind} className={input}
              onChange={(event) => {
                const provider_kind = event.currentTarget.value === "local" ? "local" : "openai";
                patch({ provider_kind, base_url: "", model_id: "" });
                setKey("");
              }}>
              <option value="local">本机回环（localhost）</option>
              <option value="openai">自定义 HTTPS（OpenAI 兼容）</option>
            </select>
          </label>}
          {isLocal && <p className={hint}>请手动填写 localhost 或 127.0.0.1；{isCustom ? "必须填写明确端口。" : "使用 HTTP 时必须填写明确端口。"}不使用局域网地址或代理。</p>}
          {isCustom && !isLocal && <p className={hint}>请手动填写 OpenAI 兼容服务的 HTTPS 基址和模型 ID；启用时需要 API Key。</p>}
          <label className={fieldBox}><span className={fieldLabel}>API 端点</span>
            <input type="text" data-testid="ai-base-url" className={`${input} font-mono`} value={draft.base_url} autoComplete="off" spellCheck={false}
              readOnly={isOfficial} placeholder={isLocal ? AI_LOCAL_ENDPOINT_EXAMPLE : "HTTPS 服务地址"}
              onChange={(event) => { patch({ base_url: event.currentTarget.value }); setKey(""); }} />
          </label>
          <label className={fieldBox}><span className={fieldLabel}>模型 ID</span>
            <input type="text" data-testid="ai-model-id" className={`${input} font-mono`} value={draft.model_id} autoComplete="off" spellCheck={false}
              readOnly={isOfficial && draft.preset !== "gemini"} placeholder={isLocal ? AI_LOCAL_MODEL_EXAMPLE : isCustom ? AI_COMPATIBLE_MODEL_EXAMPLE : undefined}
              onChange={(event) => patch({ model_id: event.currentTarget.value })} />
          </label>
          <label className={fieldBox}><span className={fieldLabel}>API Key{isLocal && "（视服务要求，可留空）"}</span>
            <input type="password" data-testid="ai-api-key" className={input} value={key} autoComplete="off" spellCheck={false}
              placeholder={hasRetainedKey ? "留空保留已保存密钥" : "输入新的 API Key"}
              onChange={(event) => { setKey(event.currentTarget.value); resetFeedback(); }} />
          </label>
          {saved.has_api_key && <p className={hint}>已保存密钥：<span data-testid="ai-masked-key" className="rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-zinc-200">{maskedKeyLabel(saved.api_key_tail)}</span>
            {changedEndpoint && " · 保存新预设或端点时将清除旧密钥，不会发送给新服务。"}</p>}
        </section>
        <div className={`${panel} divide-y divide-line`}>
          <label className={switchRow}>
            <span className="min-w-0">{draft.preset === "deepseek" ? "DeepSeek 不支持音频输入" : "允许分析压缩音频片段（仅在模型支持音频时启用）"}</span>
            <input type="checkbox" data-testid="ai-audio-enabled" checked={draft.audio_enabled} className={switchInput}
              disabled={draft.preset === "deepseek"} onChange={(event) => patch({ audio_enabled: event.currentTarget.checked })} />
          </label>
          {showThinking && <label className={switchRow}>
            <span className="min-w-0">关闭思考模式</span>
            <input type="checkbox" data-testid="ai-disable-thinking" checked={draft.disable_thinking} className={switchInput}
              onChange={(event) => patch({ disable_thinking: event.currentTarget.checked })} />
          </label>}
          <div className="space-y-2 pb-3">
            <label className={switchRow}>
              <span className="min-w-0">批量识别防限流间隔</span>
              <input type="checkbox" data-testid="ai-batch-throttle" checked={draft.batch_interval_ms > 0}
                className={switchInput} onChange={(event) => patch({
                  batch_interval_ms: event.currentTarget.checked ? AI_DEFAULT_BATCH_INTERVAL_MS : 0,
                })} />
            </label>
            {draft.batch_interval_ms > 0 && <label className={`${fieldBox} px-3.5`}>
              <span className={fieldLabel}>请求间隔（秒）</span>
              <input type="number" data-testid="ai-batch-interval-seconds" className={`${field} w-32 tabular-nums`}
                min={AI_BATCH_MIN_SECONDS} max={AI_BATCH_MAX_SECONDS} step="0.001" required
                value={intervalText ?? String(draft.batch_interval_ms / 1000)}
                onChange={(event) => { setIntervalText(event.currentTarget.value); resetFeedback(); }} />
            </label>}
            <p className={`${hint} px-3.5`}>只限制相邻两次批量识别请求的起始间隔，不影响手动识别、连接测试和语义扩写。若服务配额为 15 次/分钟、500 次/天，可先用 4.2 秒；仍可能触发限流，以服务商实际配额为准。</p>
          </div>
        </div>
        <div className="flex flex-row-reverse flex-wrap justify-start gap-2">
          <button type="submit" data-testid="ai-save-config" disabled={!canSave}
            className={btnPrimary}>{work === "save" ? "正在保存…" : "保存 AI 设置"}</button>
          <button type="button" data-testid="ai-test-connection" disabled={dirty || !saved.enabled} onClick={() => void run("test")} className={button}>
            {work === "test" ? "正在测试…" : "测试连接"}
          </button>
          {saved.has_api_key && <button type="button" data-testid="ai-clear-key" disabled={dirty} onClick={() => void run("clear")} className={button}>清除密钥</button>}
        </div>
      </fieldset>}
      {notice && <p role="status" data-testid="ai-settings-result" className="animate-rise-in text-emerald-300">{notice}</p>}
      {latency !== null && <p role="status" data-testid="ai-test-result" className="animate-rise-in text-emerald-300">连接成功 · {latency} ms</p>}
      <p data-testid="ai-privacy-note" className={`${panel} px-3.5 py-3 text-[11px] leading-relaxed text-fg-faint`}>
        密钥仅通过 Windows DPAPI 本机加密存放，绝不入库或同步上云；仅上传 ≤256 KB 缩略图或 25 秒低码率切片，不传原件，剪辑软件运行时自动暂停批量识别。
      </p>
    </form>
  );
}
