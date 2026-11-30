// 职责：在设置中引导用户启用本机 MCP、复制配置并查看整理历史。
// 输入：脱敏服务状态、用户开关与端口草稿，以及批次控制器。
// 输出：显式保存、复制和轮换操作；不在页面上保存或显示完整令牌。
import { useEffect, useRef, useState, type FormEvent } from "react";
import { errorText } from "../api/ipc";
import type { McpStatus } from "../types/generated/McpStatus";
import { McpHistory } from "./McpHistory";
import { mcp } from "./ipc";
import { mcpTokenLabel, mcpWriteHelp, parseMcpPort } from "./configRules.mjs";
import type { McpBatches } from "./useMcpBatches";

const actionClass = "rounded border border-white/10 px-3 py-1.5 text-zinc-200 hover:bg-white/10 disabled:cursor-not-allowed disabled:opacity-40";
const sectionClass = "space-y-3 rounded border border-white/10 bg-black/10 p-3";
type Feedback = { error: boolean; text: string };

export function McpSettingsTab({ batches }: { batches: McpBatches }) {
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [allowWrites, setAllowWrites] = useState(false);
  const [portDraft, setPortDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const [retry, setRetry] = useState(0);
  const pending = useRef(false);

  function applyStatus(saved: McpStatus) {
    setStatus(saved);
    setEnabled(saved.config.enabled);
    setAllowWrites(saved.config.enabled && saved.config.allow_writes);
    setPortDraft(String(saved.config.port));
  }

  useEffect(() => {
    let live = true;
    void mcp.status().then((saved) => {
      if (live) applyStatus(saved);
    }).catch((error: unknown) => {
      if (live) setFeedback({ error: true, text: `读取 MCP 状态失败：${errorText(error)}` });
    });
    return () => { live = false; };
  }, [retry]);

  const port = parseMcpPort(portDraft);
  const changed = !!status && (status.config.enabled !== enabled || status.config.port !== port
    || status.config.allow_writes !== allowWrites);
  const listeningPort = status?.listening_port ?? null;

  async function run(operation: () => Promise<string>, failure: (error: unknown) => string) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setFeedback(null);
    try { setFeedback({ error: false, text: await operation() }); }
    catch (error) { setFeedback({ error: true, text: failure(error) }); }
    finally { pending.current = false; setBusy(false); }
  }

  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!status || port === null || (!changed && !status.startup_error)) return;
    void run(async () => {
      applyStatus(await mcp.save({ enabled, port, allow_writes: enabled && allowWrites }));
      return "已保存 MCP 设置。";
    }, (error) => `保存 MCP 设置失败：${errorText(error)}`);
  }

  function copy() {
    if (listeningPort === null || changed) return;
    void run(async () => {
      await mcp.copyClientConfig(listeningPort);
      return "已复制客户端配置。此内容含令牌，请勿分享。";
    }, () => "未能复制客户端配置。请确认 MCP 正在监听且剪贴板可用，然后重试。");
  }

  function rotate() {
    if (!status?.config.enabled) return;
    void run(async () => {
      setStatus(await mcp.rotate());
      return "令牌已轮换，旧配置已失效。请重新复制并更新客户端配置。";
    }, (error) => `轮换令牌失败：${errorText(error)}`);
  }

  return (
    <div className="max-h-[calc(100vh-12rem)] space-y-3 overflow-y-auto px-5 py-4">
      <section className={sectionClass} aria-labelledby="mcp-enable-heading">
        <h3 id="mcp-enable-heading" className="font-medium text-zinc-100">1. 启用本机服务</h3>
        <p className="text-zinc-400">只监听本机回环地址。启用后，持有令牌的本机客户端可以查询在线素材库；写权限必须另行开启。</p>
        <form onSubmit={save}>
          <fieldset disabled={busy || !status} className="space-y-3 disabled:opacity-60">
            <label className="flex items-center gap-2">
              <input type="checkbox" role="switch" data-mcp-enable checked={enabled} className="accent-sky-500"
                onChange={(event) => {
                  setEnabled(event.currentTarget.checked);
                  if (!event.currentTarget.checked) setAllowWrites(false);
                }} />
              启用本机 MCP 服务
            </label>
            <label className="flex items-center gap-2">
              <input type="checkbox" role="switch" data-mcp-write checked={allowWrites} disabled={!enabled}
                className="accent-sky-500" onChange={(event) => setAllowWrites(event.currentTarget.checked)} />
              允许外部 AI 批量整理
            </label>
            <p className="text-zinc-400">{mcpWriteHelp}</p>
            <label className="flex flex-wrap items-center gap-2">
              监听端口
              <input type="text" inputMode="numeric" data-mcp-port value={portDraft} aria-invalid={!!status && port === null}
                aria-describedby="mcp-port-help" onChange={(event) => setPortDraft(event.currentTarget.value)}
                className="w-24 rounded border border-white/10 bg-[#18181b] px-2.5 py-1.5 text-zinc-100 outline-none focus:border-sky-500/60" />
              <span id="mcp-port-help" className={status && port === null ? "text-red-300" : "text-zinc-400"}>1024–65535 的整数</span>
            </label>
            <button type="submit" data-mcp-save disabled={!status || port === null || (!changed && !status.startup_error)}
              className="rounded bg-sky-600 px-3 py-1.5 text-white hover:bg-sky-500 disabled:cursor-not-allowed disabled:opacity-40">
              保存 MCP 设置
            </button>
          </fieldset>
        </form>
        <p data-mcp-status role="status" className="text-zinc-300">
          {!status ? (feedback?.error ? "状态不可用" : "正在读取状态…") : listeningPort === null
            ? (status.config.enabled ? "已启用，未监听" : "未启用") : `正在监听 127.0.0.1:${listeningPort}`}
        </p>
        {status?.startup_error && <p data-mcp-startup-error role="alert" className="break-words text-red-300">
          启动失败：{status.startup_error} 请检查端口或令牌权限，然后保存重试。
        </p>}
        {!status && feedback?.error && <button type="button" className={actionClass} onClick={() => {
          setFeedback(null);
          setRetry((value) => value + 1);
        }}>重试读取状态</button>}
      </section>
      <section className={sectionClass} aria-labelledby="mcp-copy-heading">
        <h3 id="mcp-copy-heading" className="font-medium text-zinc-100">2. 连接 MCP 客户端</h3>
        <p className="text-zinc-400">启用并保存后，复制配置并粘贴到受信任客户端的 MCP 设置中。配置包含可访问本机素材库的令牌。</p>
        <p>令牌尾号：<code data-mcp-token-suffix>{status ? mcpTokenLabel(status) : "—"}</code></p>
        <div className="flex flex-wrap gap-2">
          <button type="button" data-mcp-copy disabled={busy || listeningPort === null || changed} className={actionClass} onClick={copy}>复制客户端配置</button>
          <button type="button" data-mcp-rotate disabled={busy || !status?.config.enabled} className={actionClass} onClick={rotate}>轮换令牌</button>
        </div>
        <p className="text-zinc-400">轮换后，使用旧令牌的客户端将无法继续访问。</p>
      </section>
      {feedback && <p role={feedback.error ? "alert" : "status"} className={`break-words ${feedback.error ? "text-red-300" : "text-emerald-300"}`}>
        {feedback.text}
      </p>}
      <section className={sectionClass} aria-labelledby="mcp-history-heading">
        <h3 id="mcp-history-heading" className="font-medium text-zinc-100">3. 查看或撤销整理</h3>
        <p className="text-zinc-400">保留最近 20 批整理记录。关闭服务后仍可在此撤销；有冲突时不会强制覆盖。</p>
        <McpHistory batches={batches} />
      </section>
    </div>
  );
}
