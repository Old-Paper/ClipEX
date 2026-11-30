// 职责：按所选 AI 预设展示三步配置教程和凭据隐私说明。
// 输入：服务预设、连接方式与当前端点是否已有保存的密钥。
// 输出：三步教程，以及通过固定 Rust IPC 打开官方控制台的显式操作。
import { useState } from "react";
import type { AiProviderPreset } from "../types/generated/AiProviderPreset";
import { aiOpenPresetConsole } from "./ipc";
import { AI_COMPATIBLE_MODEL_EXAMPLE, AI_LOCAL_ENDPOINT_EXAMPLE, AI_LOCAL_MODEL_EXAMPLE, AI_PRESETS } from "./presets.mjs";

type Props = { preset: AiProviderPreset | null; local: boolean; hasKey: boolean };

export function AiSetupGuide({ preset, local, hasKey }: Props) {
  const [opening, setOpening] = useState(false);
  const [failed, setFailed] = useState(false);
  const isCustom = preset === "custom_or_local";
  const official = preset !== null && !isCustom ? preset : null;

  async function openConsole() {
    if (!official || opening) return;
    setOpening(true);
    setFailed(false);
    try {
      await aiOpenPresetConsole(official);
    } catch {
      setFailed(true);
    } finally {
      setOpening(false);
    }
  }

  return (
    <details data-testid="ai-setup-guide" open={!hasKey} className="rounded border border-white/10 bg-white/[0.03] p-3">
      <summary data-testid="ai-setup-guide-toggle" className="cursor-pointer font-medium text-zinc-100">新手配置教程（3 步上手）</summary>
      <ol className="mt-3 list-decimal space-y-2 pl-5 text-zinc-300">
        <li>
          {preset === null ? "当前是旧版配置。可继续使用；如需新预设，请先从服务预设中选择。"
            : isCustom && !local ? "准备 OpenAI 兼容服务，向服务商获取 API Key，并确认所用模型支持视觉输入。"
              : AI_PRESETS[preset].guide}
          {official && <button type="button" data-testid="ai-preset-console" disabled={opening} onClick={() => void openConsole()}
            className="ml-2 rounded border border-sky-500/30 bg-sky-500/10 px-2 py-1 text-sky-200 hover:bg-sky-500/20 disabled:opacity-40">
            前往官网获取 Key
          </button>}
          {failed && <p role="alert" className="mt-1 text-red-300">无法打开官方控制台，请稍后重试。</p>}
        </li>
        <li>
          {isCustom && local ? <>
            手动填入带端口的 localhost 或 127.0.0.1 端点，例如 <code>{AI_LOCAL_ENDPOINT_EXAMPLE}</code>；
            再填入本机加载的视觉模型 ID，例如 <code>{AI_LOCAL_MODEL_EXAMPLE}</code>。仅在服务要求时填写 API Key。
          </> : isCustom ? <>填写服务的 HTTPS 基址和视觉模型 ID（例如 <code>{AI_COMPATIBLE_MODEL_EXAMPLE}</code>，以服务商实际支持的模型为准），把密钥粘贴到 API Key 字段。</>
            : preset === null ? "检查现有端点和模型 ID，仅在需要更新凭据时填写 API Key。"
              : <>使用预填的 API 端点和模型 <code>{AI_PRESETS[preset].model_id}</code>{preset === "gemini" && "（默认值，可按需填写其他 Gemini 模型 ID）"}，把密钥粘贴到 API Key 字段。</>}
        </li>
        <li>阅读发送范围，勾选「开启 AI 洞察」并保存；再点击「测试连接」，只发送合成样本。</li>
      </ol>
    </details>
  );
}
