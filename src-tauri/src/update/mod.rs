// 职责：协调自动和手动版本检查及其可原子保存的本地设置。
// 输入：进程隔离状态、当前应用设置、固定发布传输以及时间。
// 输出：类型化检查结果；禁用自动检查与隔离环境不会发起对应请求。
mod contract;
pub(crate) mod releases;
pub(crate) mod transport;

pub use contract::{UpdateCheckResult, UpdateRelease, UpdateSettingsView};

use std::{
    future::{poll_fn, Future},
    path::Path,
    sync::{Mutex, RwLock},
    task::Poll,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

use crate::{
    models::{AppSettings, IpcError, NetworkProxyConfig},
    network_proxy, settings,
};
use releases::GitHubRelease;

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const COOLDOWN_SECONDS: i64 = 86_400;
const FAILURE_MESSAGE: &str = "无法检查更新，请检查网络后重试。";
const ISOLATED_MESSAGE: &str = "隔离测试模式下无法检查更新。";

#[derive(Clone, Copy, Default)]
struct Generations {
    auto: u64,
    channel: u64,
}

impl Generations {
    fn invalidates(self, start: Self, manual: bool) -> bool {
        self.channel != start.channel || (!manual && self.auto != start.auto)
    }
}

pub(crate) struct UpdateService {
    pub(crate) isolated: bool,
    // All checks, cancellation and update preference commits use gate → settings lock order.
    auto_started: Mutex<bool>,
    generations: watch::Sender<Generations>,
}

impl UpdateService {
    pub(crate) fn new(isolated: bool) -> Self {
        Self {
            isolated,
            auto_started: Mutex::new(false),
            generations: watch::Sender::new(Generations::default()),
        }
    }

    pub(crate) fn view(&self, settings: &AppSettings) -> UpdateSettingsView {
        UpdateSettingsView {
            current_version: CURRENT_VERSION.to_owned(),
            auto_check_updates: settings.auto_check_updates,
            include_prerelease_updates: settings.include_prerelease_updates,
            ignored_update_version: settings.ignored_update_version.clone(),
            last_update_check_ts: settings.last_update_check_ts,
            checks_available: !self.isolated,
        }
    }

    pub(crate) fn preferences(
        &self,
        dir: &Path,
        settings: &RwLock<AppSettings>,
        auto: bool,
        prerelease: bool,
    ) -> Result<UpdateSettingsView, IpcError> {
        let _gate = self.auto_started.lock().unwrap();
        let mut saved = settings.write().unwrap();
        let auto_changed = saved.auto_check_updates != auto;
        let channel_changed = saved.include_prerelease_updates != prerelease;
        if auto_changed || channel_changed {
            let mut next = saved.clone();
            next.auto_check_updates = auto;
            next.include_prerelease_updates = prerelease;
            *saved = settings::save(dir, &next)?;
            self.generations.send_modify(|generations| {
                if auto_changed {
                    generations.auto = generations.auto.wrapping_add(1);
                }
                if channel_changed {
                    generations.channel = generations.channel.wrapping_add(1);
                }
            });
        }
        Ok(self.view(&saved))
    }

    pub(crate) fn ignore(
        &self,
        dir: &Path,
        settings: &RwLock<AppSettings>,
        version: Option<&str>,
    ) -> Result<UpdateSettingsView, IpcError> {
        let version = version
            .map(|raw| {
                releases::version(raw)
                    .map(|version| version.to_string())
                    .ok_or_else(|| IpcError::new("update_version", "更新版本号无效。"))
            })
            .transpose()?;
        let mut saved = settings.write().unwrap();
        if saved.ignored_update_version != version {
            let mut next = saved.clone();
            next.ignored_update_version = version;
            *saved = settings::save(dir, &next)?;
        }
        Ok(self.view(&saved))
    }

    pub(crate) async fn check<F: Future<Output = Result<Vec<GitHubRelease>, ()>>>(
        &self,
        dir: &Path,
        settings: &RwLock<AppSettings>,
        manual: bool,
        clock: impl Fn() -> i64,
        fetch: impl FnOnce(NetworkProxyConfig) -> F,
    ) -> UpdateCheckResult {
        if self.isolated {
            return if manual {
                failed(true, ISOLATED_MESSAGE)
            } else {
                UpdateCheckResult::Skipped
            };
        }
        let (start, include_prerelease, proxy) = {
            let mut auto_started = self.auto_started.lock().unwrap();
            let saved = settings.read().unwrap();
            if !manual {
                if *auto_started
                    || !saved.auto_check_updates
                    || !cooldown_elapsed(saved.last_update_check_ts, clock())
                {
                    return UpdateCheckResult::Skipped;
                }
                *auto_started = true;
            }
            (
                *self.generations.borrow(),
                saved.include_prerelease_updates,
                network_proxy::effective(&saved),
            )
        };
        let mut generation = self.generations.subscribe();
        let mut request = std::pin::pin!(async move { fetch(proxy).await });
        let guarded_request = poll_fn(|cx| {
            // A toggle persisted before this poll must prevent starting/advancing the request.
            let _gate = self.auto_started.lock().unwrap();
            if self.generations.borrow().invalidates(start, manual) {
                return Poll::Ready(None);
            }
            request.as_mut().poll(cx).map(Some)
        });
        let response = tokio::select! {
            biased;
            _ = generation.wait_for(|latest| latest.invalidates(start, manual)) => None,
            response = guarded_request => response,
        };
        let _gate = self.auto_started.lock().unwrap();
        if self.generations.borrow().invalidates(start, manual) {
            return UpdateCheckResult::Skipped;
        }
        let items = match response {
            Some(Ok(items)) => items,
            Some(Err(())) => return failed(manual, FAILURE_MESSAGE),
            None => return UpdateCheckResult::Skipped,
        };
        let current = releases::version(CURRENT_VERSION).expect("Cargo package version is SemVer");
        let found = releases::choose(items, &current, include_prerelease);
        let mut saved = settings.write().unwrap();
        let now = clock();
        let timestamp = saved.last_update_check_ts.map_or(now, |last| now.max(last));
        if saved.last_update_check_ts != Some(timestamp) {
            let mut next = saved.clone();
            next.last_update_check_ts = Some(timestamp);
            match settings::save(dir, &next) {
                Ok(next) => *saved = next,
                Err(_) => return failed(manual, "检查完成，但无法保存检查时间。"),
            }
        }
        let settings = self.view(&saved);
        match found {
            Some(release) => UpdateCheckResult::Available {
                ignored: !manual && is_ignored(&settings, &release),
                settings,
                release,
            },
            None => UpdateCheckResult::UpToDate { settings },
        }
    }
}

fn is_ignored(settings: &UpdateSettingsView, release: &UpdateRelease) -> bool {
    let ignored = settings
        .ignored_update_version
        .as_deref()
        .and_then(releases::version);
    let found = releases::version(&release.version);
    matches!((ignored, found), (Some(a), Some(b)) if a.cmp_precedence(&b).is_eq())
}

fn failed(manual: bool, message: &str) -> UpdateCheckResult {
    UpdateCheckResult::Failed {
        message: manual.then(|| message.to_owned()),
    }
}

fn cooldown_elapsed(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|last| now.saturating_sub(last) >= COOLDOWN_SECONDS)
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
