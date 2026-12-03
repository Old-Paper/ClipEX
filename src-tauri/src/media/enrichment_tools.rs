// 职责：缓存后台媒体进程的可信工具路径，避免逐文件探测版本。
// 输入：应用 Sidecar 目录和可取消的发现请求。
// 输出：单次并行发现结果，取消且未完成时不污染缓存。
use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use crate::cancel::CancelToken;

use super::MediaTools;

#[derive(Default)]
struct Cache {
    finding: bool,
    value: Option<(Instant, Arc<MediaTools>)>,
}

#[derive(Default)]
pub(crate) struct ToolCache(Mutex<Cache>, Condvar);

impl ToolCache {
    pub(crate) fn get(&self, sidecar: Option<&Path>, cancel: &CancelToken) -> Arc<MediaTools> {
        let mut cache = self.0.lock().unwrap();
        loop {
            if cancel.is_cancelled() {
                return Arc::new(MediaTools::default());
            }
            if let Some((until, tools)) = &cache.value {
                if Instant::now() < *until {
                    return tools.clone();
                }
            }
            if !cache.finding {
                cache.finding = true;
                break;
            }
            cache = self
                .1
                .wait_timeout(cache, Duration::from_millis(100))
                .unwrap()
                .0;
        }
        drop(cache);
        let tools = Arc::new(MediaTools::discover(sidecar, cancel));
        let ttl = if tools.available() {
            Duration::from_secs(600)
        } else {
            Duration::from_secs(120)
        };
        let mut cache = self.0.lock().unwrap();
        if !cancel.is_cancelled() {
            cache.value = Some((Instant::now() + ttl, tools.clone()));
        }
        cache.finding = false;
        self.1.notify_all();
        tools
    }
}
