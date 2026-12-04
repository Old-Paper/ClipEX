// 职责：按本页稳定卡片身份维护保存状态，并只读补领丢失的原生回执。
// 输入：可信按钮提交、只读查询、已验签且代次匹配的原生状态。
// 输出：有界卡片状态和变更通知；绝不自动重发保存或公开 asset_id。
function quickFeedback(quick, status, changed) {
  const later = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const clock = performance.now.bind(performance);
  const pending = new Map();
  const expired = new Map(); // 一卡至多一个尚未重试的超时请求，仍可接收迟来的终态。
  const cards = new Map();
  const idle = { state: 'idle' };
  const noAck = '未收到 ClipEX 的保存确认，请重试；若仍失败，请重新打开素材网。';
  const full = { state: 'failed', message: '本页保存记录已满，请重新打开素材网后重试。' };
  let serial = 0;
  let enabled = false;

  function get(key) {
    return cards.get(key) || (cards.size >= 500 ? full : idle);
  }

  function finish(entry, state, message, assetId, timeout = false) {
    cancel(entry.timer);
    pending.delete(entry.id);
    if (timeout) expired.set(entry.id, entry);
    else expired.delete(entry.id);
    cards.set(entry.key, { state, message, assetId, id: entry.id });
    changed(entry.key);
  }

  function query(entry) {
    if (pending.get(entry.id) !== entry || clock() - entry.lastQuery < 1000) return;
    entry.lastQuery = clock();
    status(entry.id); // Never a submission: no URL, item, or fresh request ID.
  }

  function poll(entry) {
    if (pending.get(entry.id) !== entry) return;
    if (document.visibilityState === 'hidden') { entry.timer = null; return; }
    if (++entry.misses > 3 || ++entry.rounds > 360) {
      finish(entry, 'failed', noAck, null, true);
      return;
    }
    query(entry);
    entry.timer = later(() => poll(entry), entry.acked ? 10000 : 2000);
  }

  function start(key, item) {
    if (!enabled || !key || !item || !['idle', 'failed'].includes(get(key).state)) return false;
    if (!cards.has(key) && cards.size >= 500) { changed(key); return false; }
    expired.delete(get(key).id);
    if (pending.size >= 12) {
      cards.set(key, { state: 'failed', message: '同时保存的素材过多，请等待已有下载完成后重试。' });
      changed(key);
      return false;
    }
    const id = `quick-${++serial}`;
    const entry = { id, key, misses: 0, rounds: 0, lastQuery: -Infinity };
    pending.set(id, entry);
    cards.set(key, { state: 'saving' });
    entry.timer = later(() => poll(entry), 2000);
    changed(key);
    try {
      if (quick(id, item)) return true;
    } catch { /* 同步拒绝也显示明确失败。 */ }
    finish(entry, 'failed', noAck);
    return false;
  }

  function feedback({ request_id: id, state, message, asset_id } = {}) {
    const entry = pending.get(id) || expired.get(id);
    if (!entry) return;
    if (state === 'accepted' || state === 'downloading') {
      if (!pending.has(id)) return;
      entry.acked = true;
      entry.misses = 0;
    } else if (state === 'failed') {
      finish(entry, state, typeof message === 'string' ? message.trim().slice(0, 240) : '');
    } else if (['saved', 'duplicate'].includes(state) && typeof asset_id === 'string' && asset_id.length > 0) {
      finish(entry, state, '', asset_id);
    }
  }

  function reset() {
    enabled = false;
    for (const { timer } of pending.values()) cancel(timer);
    pending.clear();
    expired.clear();
    cards.clear();
  }

  function recover() {
    for (const entry of pending.values()) {
      if (document.visibilityState === 'hidden') {
        cancel(entry.timer);
        entry.timer = null;
      } else {
        if (entry.timer === null) {
          entry.misses = 0;
          entry.timer = later(() => poll(entry), entry.acked ? 10000 : 2000);
        }
        query(entry);
      }
    }
  }
  return { start, feedback, reset, recover, get, hasCards: () => cards.size > 0,
    enabled: () => enabled, ready: (allow) => { enabled = allow; } };
}

const quickCaption = { idle: '↓ 保存', saving: '保存中…', saved: '✓ 已保存', duplicate: '✓ 已在库中', failed: '保存失败，重试' };
function quickPaint(host, button, status, record, enabled) {
  const { state, message } = record;
  const caption = quickCaption[state];
  const reason = state === 'failed' ? message || '未能保存素材，请检查素材网与入库目录后重试。' : '';
  if (button.textContent !== caption) button.textContent = caption;
  if (status.textContent !== reason) status.textContent = reason;
  button.disabled = !enabled || !['idle', 'failed'].includes(state);
  host.setAttribute('data-clipex-state', state);
  host.setAttribute('aria-label', [caption, reason].filter(Boolean).join('：'));
}
