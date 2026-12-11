// 职责：展示实际选中工具的来源、路径、协议能力与构建许可。
// 输入：共享引擎快照及用户明确触发的重检、原生文件选择和恢复操作。
// 输出：逐工具的可读诊断与操作反馈，不要求重启或另行保存。
import { useEffect, useRef, useState } from "react";
import { changeEngine, readEngineHealth, useEngineHealth } from "../api/mediaEngine";
import { errorText } from "../api/ipc";
import type { MediaToolKind } from "../types/generated/MediaToolKind";
import type { MediaToolHealth } from "../types/generated/MediaToolHealth";
import { btnOutlineSm as button, card, cardTitle, hint } from "./settingsUi";

const sources = { custom: "手动指定", bundled: "默认侧车", path: "系统 PATH", none: "未找到" };

export function MediaEngineCard() {
  const health = useEngineHealth();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const running = useRef(false);
  useEffect(() => {
    let live = true;
    void readEngineHealth().catch(() => { if (live) setError("无法读取引擎状态，请重新检测。"); });
    return () => { live = false; };
  }, []);

  async function act(action: Parameters<typeof changeEngine>[0]) {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const value = await changeEngine(action);
      setNotice(!value ? "已取消，工具路径未更改。" : action === "refresh" ? "检测完成。"
        : action === "restore" ? "已清除手动指定路径。" : "工具路径已更新。");
    } catch (failure) { setError(`操作失败：${errorText(failure)}`); }
    finally { running.current = false; setBusy(false); }
  }

  return <section data-media-engine aria-labelledby="media-engine-title" className={card}>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h3 id="media-engine-title" className={cardTitle}>媒体引擎（FFmpeg）</h3>
      <p role="status" className={`inline-flex items-center gap-1.5 text-[11px] ${health?.ready ? "text-emerald-300" : "text-amber-200"}`}>
        <span aria-hidden="true" className={`size-1.5 shrink-0 rounded-full ${health?.ready ? "bg-emerald-400" : "bg-amber-400"}`} />
        {health ? `${health.ready ? "已就绪" : "未就绪"} · ${health.message}` : error ? "状态未知" : "正在读取诊断…"}
      </p>
    </div>
    {(["ffmpeg", "ffprobe"] as const).map((kind) => <div key={kind} className="space-y-1.5 rounded-ctl border border-line bg-ink-0/60 p-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <strong className="font-mono text-[12px] font-medium text-zinc-100">{kind}.exe</strong>
        <button type="button" data-engine-picker={kind} aria-label={`手动指定路径：${kind}.exe`}
          className={button} disabled={busy} onClick={() => void act(kind)}>手动指定路径</button>
      </div>
      {health && <ToolFacts kind={kind} tool={health[kind]} />}
    </div>)}
    <div className="flex flex-wrap gap-2">
      <button type="button" disabled={busy} className={button} onClick={() => void act("refresh")}>重新检测</button>
      <button type="button" disabled={busy} className={button} onClick={() => void act("restore")}>恢复默认侧车</button>
    </div>
    <p className={hint}>两项工具就绪后，每次重新检测最多重试 64 项失败的波形或缩略图。损坏的素材可能仍无法解码。</p>
    {busy && <p role="status" className="text-fg-muted">正在处理…</p>}
    {notice && <p role="status" className="text-emerald-300">{notice}</p>}
    {error && <p role="alert" className="break-words text-red-300">{error}</p>}
  </section>;
}

function ToolFacts({ kind, tool }: { kind: MediaToolKind; tool: MediaToolHealth }) {
  return <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 break-all text-[11px] [&_dt]:text-fg-faint [&_dd]:text-zinc-300">
    <dt>来源</dt><dd data-engine-source={kind}>{sources[tool.source]}</dd>
    <dt>路径</dt><dd className="select-text font-mono">{tool.path ?? "未找到可执行文件"}</dd>
    <dt>版本</dt><dd>{tool.version ?? "未能检测"}</dd>
    <dt>构建许可</dt><dd>{tool.license ?? "未能确认"}</dd>
    <dt>文件句柄协议</dt><dd>{tool.fd_protocol ? "支持 fd" : "未检测到 fd 支持"}</dd>
    {!tool.available && <><dt>诊断</dt><dd className="!text-amber-200">{tool.message}</dd></>}
  </dl>;
}
