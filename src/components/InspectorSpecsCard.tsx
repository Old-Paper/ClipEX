// 职责：在单选检查器中呈现文件属性与格式化的专业媒体规格。
// 输入：素材卡、索引体积、只读探测结果以及显式路径操作。
// 输出：按媒体类型组织的规格、空值占位与简洁异常提示。
import type { ReactNode } from "react";
import { useAssetMediaSpecs } from "../hooks/useAssetMediaSpecs";
import { formatDuration, MEDIA_LABEL } from "../lib/media";
import type { ScopeReader } from "../lib/workspaceTabs";
import type { AssetCardView } from "../types/generated/AssetCardView";
import type { AssetMediaSpecs } from "../types/generated/AssetMediaSpecs";

const EMPTY = "—";
const CLOCK = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
});

const MEDIA_ERRORS: Readonly<Record<string, string>> = {
  media_specs_offline: "原文件缺失、离线或无法访问",
  media_specs_decode: "文件损坏或无法读取媒体信息",
  media_specs_too_large: "文件超出安全预览上限",
};

export function InspectorSpecsCard({ card, indexedSize, indexedCodec, reloadToken, scopeEpoch, readScope, children }: {
  card: AssetCardView;
  indexedSize: string | null;
  indexedCodec: string | null;
  reloadToken: number;
  scopeEpoch: number;
  readScope: ScopeReader;
  children: ReactNode;
}) {
  const { state, specs, code } = useAssetMediaSpecs(card.asset_id, reloadToken, scopeEpoch, readScope);
  const kind = specs && specs.kind !== "other" ? specs.kind : card.media_type ?? "other";
  const ext = card.ext || (/\.([^./\\]+)$/.exec(card.file_name ?? "")?.[1] ?? "");
  const alert = code && Object.prototype.hasOwnProperty.call(MEDIA_ERRORS, code) ? MEDIA_ERRORS[code] : null;
  return (
    <section data-testid="inspector-specs" data-state={state} aria-label="素材规格" className="mt-1.5 space-y-2">
      <dl className="grid gap-1 text-[11px]">
        <Field spec="file-size" label="大小" value={fileSize(specs?.fileSize ?? indexedSize)} />
        <Field spec="modified" label="修改时间" value={modified(specs?.modifiedAtMs)} />
      </dl>
      {children}
      {alert && <p role="status" className="text-[11px] text-amber-300/85">{alert}</p>}
      <div className="rounded-md border border-white/[0.08] bg-black/10 px-2.5 py-2">
        <div className="mb-1.5 flex flex-wrap items-center justify-between gap-x-1.5 gap-y-1">
          <h4 className="text-[11px] font-medium text-zinc-300">{MEDIA_LABEL[kind === "psd" || kind === "exr" ? "image" : kind]}规格</h4>
          {kind === "audio" && specs?.kind === "audio" && <AudioQuality specs={specs} />}
        </div>
        <dl className="grid gap-1 text-[11px]">
          <Field spec="format" label="格式" value={ext.toUpperCase() || (specs?.kind === "image" ? specs.format : null)} />
          {kind === "audio" && <AudioFields specs={specs?.kind === "audio" ? specs : null} fallbackDuration={card.duration_ms} />}
          {kind === "video" && <VideoFields specs={specs?.kind === "video" ? specs : null} card={card} indexedCodec={indexedCodec} />}
          {(kind === "image" || kind === "psd" || kind === "exr") && (
            <ImageFields specs={specs?.kind === "image" || specs?.kind === "psd" || specs?.kind === "exr" ? specs : null} card={card} />
          )}
        </dl>
      </div>
    </section>
  );
}

type Audio = Extract<AssetMediaSpecs, { kind: "audio" }>;
type Video = Extract<AssetMediaSpecs, { kind: "video" }>;
type Still = Extract<AssetMediaSpecs, { kind: "image" | "psd" | "exr" }>;

function AudioQuality({ specs }: { specs: Audio }) {
  const rate = specs.bitrate;
  const label = specs.lossless === true ? "无损"
    : specs.lossless !== false || !positive(rate) ? null
    : rate >= 320_000 ? "高音质 320k"
    : rate >= 128_000 ? "标准" : "低码率 <128k";
  if (!label) return null;
  return (
    <span data-testid="audio-quality" className="rounded-full bg-sky-500/15 px-2 py-0.5 text-[10px] text-sky-200">
      {label}
    </span>
  );
}

function AudioFields({ specs, fallbackDuration }: { specs: Audio | null; fallbackDuration: number | null }) {
  const lufs = specs?.integratedLufs;
  return (
    <>
      <Field spec="audio-codec" label="音频编码" value={codec(specs?.audioCodec)} />
      <Field spec="bitrate" label="码率" value={bitrate(specs?.bitrate)} />
      <Field spec="sample-rate" label="采样率" value={sampleRate(specs?.sampleRate)} />
      <Field spec="bit-depth" label="位深" value={unit(specs?.bitDepth, "bit")} />
      <Field spec="channels" label="声道" value={channels(specs?.channels, specs?.channelLayout)} />
      <Field spec="duration" label="时长" value={formatDuration(specs?.durationMs ?? fallbackDuration)} />
      <Field spec="loudness" label="响度" value={lufs != null && Number.isFinite(lufs) ? `${lufs.toFixed(1)} LUFS` : null} />
    </>
  );
}

function VideoFields({ specs, card, indexedCodec }: { specs: Video | null; card: AssetCardView; indexedCodec: string | null }) {
  const dimensions = resolution(specs?.width ?? card.width, specs?.height ?? card.height);
  const audio = specs?.audio;
  return (
    <>
      <Field spec="resolution" label="分辨率" value={join(dimensions, specs?.aspectRatio)} />
      <Field spec="frame-rate" label="帧率" value={unit(specs?.fps, "fps", 3)} />
      <Field spec="video-codec" label="视频编码" value={codec(specs?.videoCodec ?? indexedCodec)} />
      <Field spec="bit-depth" label="位深" value={join(unit(specs?.bitDepth, "bit"), specs?.chroma)} />
      <Field spec="bitrate" label="码率" value={bitrate(specs?.bitrate)} />
      <Field spec="audio-track" label="音轨" value={audio
        ? join(codec(audio.audioCodec), sampleRate(audio.sampleRate), channels(audio.channels, audio.channelLayout)) || "有音轨"
        : specs ? "无音轨" : null} />
      <Field spec="duration" label="时长" value={formatDuration(specs?.durationMs ?? card.duration_ms)} />
    </>
  );
}

function ImageFields({ specs, card }: { specs: Still | null; card: AssetCardView }) {
  const alpha = specs?.hasAlpha;
  const color = specs?.kind === "psd" ? specs.colorMode : specs?.colorSpace;
  return (
    <>
      <Field spec="resolution" label="分辨率" value={resolution(specs?.width ?? card.width, specs?.height ?? card.height)} />
      <Field spec="color-space" label="色彩空间" value={color} />
      <Field spec="bit-depth" label="位深" value={unit(specs?.bitDepth, "bit")} />
      <Field spec="alpha" label="透明度" value={alpha == null ? null : alpha ? "含 Alpha" : "不透明"} />
      {specs?.kind === "psd" && <Field spec="layers" label="图层" value={specs.layers == null ? null : String(specs.layers)} />}
      {specs?.kind === "exr" && <Field spec="compression" label="压缩" value={specs.compression} />}
    </>
  );
}

function Field({ spec, label, value }: { spec: string; label: string; value?: string | null }) {
  return (
    <div data-spec={spec} className="grid grid-cols-[3.25rem_minmax(0,1fr)] gap-2">
      <dt className="text-zinc-400">{label}</dt>
      <dd className="selectable-text break-words text-zinc-200 tabular-nums">{value || EMPTY}</dd>
    </div>
  );
}

function positive(value: number | null | undefined): value is number {
  return value != null && Number.isFinite(value) && value > 0;
}

function unit(value: number | null | undefined, suffix: string, precision = 0): string | null {
  return positive(value) ? `${Number(value.toFixed(precision))} ${suffix}` : null;
}

function join(...values: Array<string | null | undefined>): string {
  return values.filter(Boolean).join(" · ");
}

function fileSize(value: number | string | null): string | null {
  if (value == null || value === "") return null;
  const bytes = Number(value);
  if (!Number.isFinite(bytes) || bytes < 0) return null;
  if (bytes < 1024) return `${bytes} B`;
  const power = Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024)));
  return `${Number((bytes / 1024 ** power).toFixed(2))} ${["B", "KiB", "MiB", "GiB", "TiB"][power]}`;
}

function modified(ms: number | undefined): string | null {
  if (ms == null) return null;
  const date = new Date(ms);
  return Number.isFinite(date.getTime()) ? CLOCK.format(date) : null;
}

function resolution(width: number | null, height: number | null): string | null {
  return positive(width) && positive(height) ? `${width}×${height}` : null;
}

function codec(value: string | null | undefined): string | null {
  if (!value) return null;
  switch (value.toLowerCase()) {
    case "h264": return "H.264";
    case "hevc": return "H.265 / HEVC";
    case "prores": return "ProRes";
    case "opus": return "Opus";
    case "vorbis": return "Vorbis";
    case "pcm_s16le": return "PCM S16LE";
    case "pcm_s24le": return "PCM S24LE";
    case "pcm_s32le": return "PCM S32LE";
    default: return value.toUpperCase();
  }
}

function sampleRate(value: number | null | undefined): string | null {
  return positive(value) ? unit(value / 1_000, "kHz", 3) : null;
}

function bitrate(value: number | null | undefined): string | null {
  if (!positive(value)) return null;
  return value >= 1_000_000 ? unit(value / 1_000_000, "Mb/s", 2) : unit(value / 1_000, "kb/s", 1);
}

function channels(count: number | null | undefined, layout: string | null | undefined): string | null {
  if (layout === "mono" || (!layout && count === 1)) return "单声道";
  if (layout === "stereo" || (!layout && count === 2)) return "立体声";
  return join(unit(count, "声道"), layout) || null;
}
