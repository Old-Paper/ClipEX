// 职责：为已通过浏览器 CORS 读取的媒体建立可旁路的单例 Web Audio 链。
// 输入：当前装载的媒体、用户偏好与综合 LUFS。
// 输出：标准化时连接增益和压缩器，关闭时直通；未验证的源不接管。
import { gainForLoudness } from "./loudness";

let context: AudioContext | null = null;
let resumePending = false;
const nodes = new WeakMap<HTMLMediaElement, MediaElementAudioSourceNode>();
interface Graph {
  element: HTMLMediaElement;
  source: MediaElementAudioSourceNode;
  gain: GainNode;
  output: GainNode;
  compressor: DynamicsCompressorNode;
  connected: boolean;
  enabled: boolean;
}
let active: Graph | null = null;

export function prepareAudioContext(onRunning: () => void): void {
  // Before the first gesture, hover must keep native output without a suspended context.
  if (resumePending || context?.state === "running" || !navigator.userActivation?.hasBeenActive) return;
  try {
    context ??= new AudioContext();
    if (context.state === "running") return;
    const resume = context.resume();
    resumePending = true;
    void resume.then(() => {
      resumePending = false;
      onRunning();
    }, () => { resumePending = false; });
  } catch { /* Native media output remains available. */ }
}

export function releaseAudioGraph(element: HTMLMediaElement): void {
  if (active?.element !== element) return;
  active.source.disconnect();
  active.gain.disconnect();
  active.output.disconnect();
  active.compressor.disconnect();
  active = null;
}

/** Creating a source permanently redirects this element; never reuse it for an opaque load. */
export function hasAudioSource(element: HTMLMediaElement): boolean {
  return nodes.has(element);
}

export function applyAudioGraph(
  element: HTMLMediaElement,
  corsVerified: boolean,
  enabled: boolean,
  lufs: number | null,
  volume: number,
): boolean {
  if (!context || (!corsVerified && !nodes.has(element)) || (!nodes.has(element) && (!enabled || context.state !== "running"))) {
    return false;
  }
  if (!active) {
    try {
      const gain = context.createGain();
      const output = context.createGain();
      const compressor = context.createDynamicsCompressor();
      compressor.threshold.value = -3;
      compressor.knee.value = 3;
      compressor.ratio.value = 12;
      compressor.attack.value = 0.003;
      compressor.release.value = 0.15;
      const source = nodes.get(element) ?? context.createMediaElementSource(element);
      nodes.set(element, source);
      active = { element, source, gain, output, compressor, connected: false, enabled };
    } catch {
      return false;
    }
  }
  const { source, gain, output, compressor } = active;
  if (active.element !== element) return false;
  gain.gain.value = enabled ? gainForLoudness(lufs) : 1;
  output.gain.value = volume;
  if (!active.connected || enabled !== active.enabled) {
    source.disconnect();
    gain.disconnect();
    compressor.disconnect();
    output.disconnect();
    if (enabled) {
      source.connect(gain);
      gain.connect(compressor);
      compressor.connect(output);
    } else {
      source.connect(output);
    }
    output.connect(context.destination);
    active.enabled = enabled;
    active.connected = true;
  }
  return true;
}
