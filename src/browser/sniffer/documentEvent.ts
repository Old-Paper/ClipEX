// 职责：为主文档保留一条固定的原生事件订阅，并按标签投递。
// 输入：Rust 定向主窗的事件及短寿命的标签消费者。
// 输出：共享注册确认与同步解绑；已排队事件仍可安全抵达主文档。
import { listen } from "@tauri-apps/api/event";

export function documentTabEvent<T extends { tab_id: string }>(event: string) {
  const consumers = new Set<{ tabId: string; receive: (payload: T) => void }>();
  let registration: Promise<void> | undefined;

  function connect() {
    // Tauri owns the listener until this WebView is destroyed. Calling its stop here
    // would delete the JS callback while an already queued native event can still arrive.
    return registration ??= listen<T>(event, ({ payload }) => {
      for (const consumer of [...consumers]) {
        if (consumer.tabId === payload.tab_id && consumers.has(consumer)) consumer.receive(payload);
      }
    }).then(() => {}, (error: unknown) => {
      registration = undefined;
      throw error;
    });
  }

  return (tabId: string, receive: (payload: T) => void) => {
    const consumer = { tabId, receive };
    consumers.add(consumer);
    const stop = () => { consumers.delete(consumer); };
    const ready = connect().catch((error: unknown) => {
      stop();
      throw error;
    });
    return { ready, stop };
  };
}
