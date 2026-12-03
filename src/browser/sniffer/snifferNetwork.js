// 职责：安装不改变网页响应的有界网络观察。
// 输入：页面代次、Pinterest JSON 解析器及媒体观察回调。
// 输出：fetch、XHR、Performance 的当前页媒体，丢弃换页后的结果。
function snifferNetwork({ route, generation, since, discover, pin, asUrl, then }) {
  const apply = Reflect.apply;
  const current = (start, callback) => {
    route();
    if (start === generation()) callback();
  };
  const pinJson = (url, type) => pin && typeof type === 'string' &&
    /(?:[/+]json)(?:\s*;|\s*$)/i.test(type) && asUrl(url)?.origin === location.origin;

  if (typeof window.fetch === 'function') {
    const fetch = window.fetch;
    window.fetch = function (...args) {
      route();
      const start = generation();
      const original = apply(fetch, this, args);
      try {
        then(original, (response) => {
          try {
            current(start, () => {
              const type = response.headers.get('content-type');
              discover(response.url, type);
              if (pinJson(response.url, type)) {
                then(pin.responseJson(response, (text) => current(start, () => pin.json(text))), undefined, () => {});
              }
            });
          } catch { /* 不更改页面收到的响应或 Promise。 */ }
        }, () => {});
      } catch { /* 原样返回非标准 fetch 包装器的返回值。 */ }
      return original;
    };
  }

  if (typeof XMLHttpRequest === 'function') {
    const open = XMLHttpRequest.prototype.open;
    const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
    const remove = Function.prototype.call.bind(EventTarget.prototype.removeEventListener);
    const listeners = new WeakMap();
    XMLHttpRequest.prototype.open = function (...args) {
      const result = apply(open, this, args);
      route();
      const start = generation();
      const previous = listeners.get(this);
      if (previous) remove(this, 'load', previous);
      const loaded = (event) => {
        if (!event.isTrusted) return;
        remove(this, 'load', loaded);
        try {
          current(start, () => {
            const type = this.getResponseHeader('content-type');
            discover(this.responseURL, type);
            if (pinJson(this.responseURL, type)) {
              if (this.responseType === 'json') pin.inspect(this.response);
              else if (!this.responseType || this.responseType === 'text') pin.json(this.responseText);
            }
          });
        } catch { /* 忽略不支持的响应类型。 */ }
      };
      listeners.set(this, loaded);
      listen(this, 'load', loaded);
      return result;
    };
  }

  try {
    const observer = new PerformanceObserver((list) => {
      route();
      const started = since();
      for (const resource of list.getEntries().slice(0, 512)) {
        if (resource.startTime >= started) discover(resource.name, resource.contentType);
      }
    });
    observer.observe({ type: 'resource', buffered: true });
  } catch { /* 旧 Runtime 仍可通过其他入口观察。 */ }
}
