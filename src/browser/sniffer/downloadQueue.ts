// 职责：限制主窗口素材嗅探下载和缩略图的 IPC 并发。
// 输入：可在开始前重新校验的带归属任务。
// 输出：按入队顺序执行，并可移除已经离开作用域的等待任务。
function createQueue(limit: number) {
  const pending: { owner: object; run: () => Promise<void> }[] = [];
  let running = 0;

  function drain() {
    while (running < limit) {
      const job = pending.shift();
      if (!job) return;
      running++;
      void (async () => {
        try { await job.run(); }
        finally { running--; drain(); }
      })();
    }
  }

  return {
    add(owner: object, run: () => Promise<void>) {
      pending.push({ owner, run });
      drain();
    },
    discard(owner: object) {
      for (let index = pending.length - 1; index >= 0; index--) {
        if (pending[index].owner === owner) pending.splice(index, 1);
      }
    },
  };
}

// 站点切换会重新挂载面板，但在途 IPC 仍占用全局并发槽。
export const downloadQueue = createQueue(3);
export const thumbnailQueue = createQueue(2);
