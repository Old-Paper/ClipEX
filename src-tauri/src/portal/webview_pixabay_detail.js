// 职责：在当前 Pixabay 文档发起一次受限的同源详情读取。
// 输入：原生已校验的详情、素材编号、临时结果键与静态提取器。
// 输出：仅无副作用的标签快照；不执行 HTML、导航或引入桥接。
({ page, href, id, key, read }, collect) => {
  if (window !== window.top || location.href !== page) return null;
  if (read) {
    const result = window[key] ?? null;
    if (result !== null) delete window[key];
    return result;
  }
  const endpoint = new URL(href);
  if (endpoint.origin !== location.origin || endpoint.username || endpoint.password || endpoint.hash) return false;
  const limit = 512 * 1024;
  const timeout = 5000;
  (async () => {
    try {
      const signal = AbortSignal.timeout(timeout);
      const response = await fetch(endpoint.href, {
        method: 'GET', mode: 'same-origin', credentials: 'same-origin', redirect: 'error',
        cache: 'no-store', signal,
      });
      if (!response.ok || response.url !== endpoint.href || !response.body ||
          Number(response.headers.get('content-length')) > limit ||
          !/^text\/html\b/i.test(response.headers.get('content-type') ?? '')) {
        if (response.body) void response.body.cancel();
        return;
      }
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let html = '';
      let size = 0;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        size += value.byteLength;
        if (size > limit) { void reader.cancel(); return; }
        html += decoder.decode(value, { stream: true });
      }
      html += decoder.decode();
      if (signal.aborted || location.href !== page) return;
      // Template contents are inert, including scripts and resource-bearing elements.
      const template = document.createElement('template');
      template.innerHTML = html;
      const { tags } = collect(template.content, endpoint.href, id, true);
      if (signal.aborted || location.href !== page) return;
      Object.defineProperty(window, key, { value: tags, configurable: true });
      setTimeout(() => { delete window[key]; }, timeout);
    } catch { /* No fallback failures interfere with filing. */ }
  })();
  return true;
}
