// 职责：旁路采样真实媒体音频图的输出，不改变播出链路。
// 输入：待验收 WebView2 渲染器内的 AudioContext 和媒体元素。
// 输出：媒体状态、输出信号及响度补偿与限幅接线的观测值。
export function observeAudio() {
  // Tap only the existing speaker signal; this branch does not feed the destination or enable a fallback route.
  const taps = [];
  const contexts = new Map();
  const originalSource = AudioContext.prototype.createMediaElementSource;
  AudioContext.prototype.createMediaElementSource = function (media) {
    // Optional isolated fault injection: fail before redirecting the element, leaving native PCM intact.
    if (window.__step12aForceNative && media.dataset.singleton === 'audio') {
      window.__step12aForcedNativeAttempts = (window.__step12aForcedNativeAttempts ?? 0) + 1;
      throw new DOMException('Synthetic graph attachment failure', 'NotSupportedError');
    }
    const result = originalSource.call(this, media);
    const sources = contexts.get(this) ?? [];
    sources.push(media);
    contexts.set(this, sources);
    return result;
  };
  const upstream = new WeakMap();
  const originalConnect = AudioNode.prototype.connect;
  AudioNode.prototype.connect = function (target, ...args) {
    const result = originalConnect.call(this, target, ...args);
    if (target instanceof AudioNode) upstream.set(target, this);
    if (target === this.context.destination && contexts.has(this.context)) {
      let tap = taps.find((entry) => entry.node === this);
      if (!tap) {
        const analyser = this.context.createAnalyser();
        analyser.fftSize = 1024;
        tap = { node: this, analyser, media: contexts.get(this.context) };
        taps.push(tap);
      }
      originalConnect.call(this, tap.analyser);
    }
    return result;
  };
  window.__step12aAudio = (kind) => {
    const media = document.querySelector(`[data-singleton="${kind}"]`);
    if (!media) return null;
    const readings = taps.filter((tap) => tap.media.includes(media)).map(({ node, analyser }) => {
      const values = new Float32Array(analyser.fftSize);
      analyser.getFloatTimeDomainData(values);
      const rms = Math.sqrt(values.reduce((sum, value) => sum + value * value, 0) / values.length);
      const compressor = upstream.get(node);
      return { rms, volumeGain: node.gain?.value ?? null, normalizationGain: upstream.get(compressor)?.gain?.value ?? null,
        limiter: compressor instanceof DynamicsCompressorNode, state: node.context.state };
    });
    return {
      hasSource: Boolean(media.currentSrc), sourceAttribute: media.hasAttribute('src'),
      time: media.currentTime, paused: media.paused, ready: media.readyState,
      muted: media.muted, volume: media.volume, route: new URL(media.currentSrc || location.href).hostname,
      readings,
    };
  };
}
