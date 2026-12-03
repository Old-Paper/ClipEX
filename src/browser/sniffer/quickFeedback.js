// 职责：管理当前文档的一次提交、五秒 ACK 及其终态反馈。
// 输入：桥就绪/提交回调、已验证控件目标、原生状态。
// 输出：只更新同一请求上下文的按钮状态，绝不自动重发。
function quickFeedback(quick) {
  const later = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const pending = new Map();
  const noAck = '未收到 ClipEX 的保存确认，请重试；若仍失败，请重新打开素材网。';
  let serial = 0;
  let enabled = false;

  function finish(id, state, message) {
    const entry = pending.get(id);
    if (!entry) return;
    cancel(entry.timer);
    pending.delete(id);
    entry.show(state, message);
  }

  function start(item, show) {
    if (!enabled || !item) return false;
    if (pending.size >= 12) {
      show('failed', '同时保存的素材过多，请等待已有下载完成后重试。');
      return false;
    }
    const id = `quick-${++serial}`;
    pending.set(id, { show, timer: later(() => finish(id, 'failed', noAck), 5000) });
    show('downloading');
    try {
      if (quick(id, item)) return true;
    } catch { /* 同步拒绝也显示明确失败。 */ }
    finish(id, 'failed', noAck);
    return false;
  }

  function feedback({ request_id: id, state, message } = {}) {
    const entry = pending.get(id);
    if (!entry) return;
    if (state === 'accepted' || state === 'downloading') cancel(entry.timer);
    if (state === 'saved' || state === 'failed') {
      finish(id, state, typeof message === 'string' ? message.trim().slice(0, 240) : '');
    }
  }

  function reset() {
    enabled = false;
    for (const { timer } of pending.values()) cancel(timer);
    pending.clear();
  }

  return { start, feedback, reset, enabled: () => enabled, ready: (allow) => { enabled = allow; } };
}
