// 职责：串行准备与发送已经明确请求的切片，并控制异常退避。
// 输入：已排队的素材、当前设置及取消信号。
// 输出：独立 AI 结果、固定错误码和批量进度。
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{payload, prompt, queue::Task, source, transport::Failure, AiService};
use crate::{
    cancel::CancelToken,
    db::ai::AiLocation,
    models::{AiStatus, AiSuggestion, AssetAi},
};

#[path = "worker_dispatch.rs"]
mod dispatch;

impl AiService {
    pub(super) async fn run(self: Arc<Self>) {
        loop {
            let (work, wait) = {
                let settings = self.settings.lock().unwrap();
                let mut queue = self.queue.lock().unwrap();
                let interval =
                    Duration::from_millis(u64::from(settings.effective_batch_interval_ms()));
                if !queue.waiting() {
                    queue.running = false;
                    return;
                }
                let editor = (self.editor_active)();
                // Never reserve the shared connection slot while waiting for the batch deadline.
                let work = if queue.ready(editor, interval) {
                    self.single
                        .try_acquire()
                        .ok()
                        .and_then(|permit| queue.next(editor, interval).map(|task| (task, permit)))
                } else {
                    None
                };
                // Guard has no notification hook; re-check it while sleeping for a deadline.
                let poll = Duration::from_millis(if editor { 100 } else { 20 });
                let wait = queue
                    .batch_delay(interval)
                    .filter(|delay| !delay.is_zero())
                    .map_or(poll, |delay| delay.min(poll));
                (work, wait)
            };
            if let Some((mut task, _permit)) = work {
                let error = self.analyze(&mut task).await.err();
                let mut queue = self.queue.lock().unwrap();
                if error == Some(DEFER) {
                    queue.defer(task);
                } else {
                    queue.finish(&task, error);
                }
            } else {
                tokio::select! {
                    _ = self.queue_changed.notified() => {},
                    _ = tokio::time::sleep(wait) => {},
                }
            }
        }
    }

    async fn analyze(self: &Arc<Self>, task: &mut Task) -> Result<(), &'static str> {
        let (endpoint, key, settings) = {
            let settings = self.settings.lock().unwrap();
            let (endpoint, key) = self.connection(&settings).map_err(|e| e.code)?;
            (endpoint, key, settings.clone())
        };
        let service = self.clone();
        let asset = task.asset.clone();
        let root = task.root.clone();
        let token = task.cancel.clone();
        let audio = settings.audio_enabled;
        // Keep the non-delete/non-write handle until the request has finished.
        let (location, file, prepared) = tauri::async_runtime::spawn_blocking(move || {
            service.prepare(&asset, &root, audio, &token)
        })
        .await
        .map_err(|_| "ai_payload_failed")??;
        let key = key.as_ref().map(|k| k.as_str());
        if !task.manual && !self.batch_allowed() {
            return Err(DEFER);
        }
        let output = match prepared {
            Ok(payload::Prepared::Send(payload)) => {
                dispatch::suggest(self, task, &location, &endpoint, key, payload)
                    .await
                    .and_then(|result| {
                        if source::safe_result(&result, key) {
                            Ok(result)
                        } else {
                            Err(Failure::new("ai_unsafe_output", "模型返回了不安全的内容。"))
                        }
                    })
            }
            Ok(payload::Prepared::ShortAudio) => Ok(AiSuggestion {
                asset_category: prompt::SFX.to_owned(),
                summary: "时长过短，按短音效归类".to_owned(),
                moods: vec![super::category_guard::UNASSESSED_MOOD.into()],
                ..Default::default()
            }),
            Err(err) => Err(err),
        };
        if task.cancel.is_cancelled() {
            return Err("ai_cancelled");
        }
        if output.as_ref().is_err_and(|err| err.code == DEFER) {
            return Err(DEFER);
        }
        let (status, suggestion, error_code) = match output {
            Ok(result) => (AiStatus::Ready, result, None),
            Err(err) => {
                let status = if err.code == "ai_payload_unsupported" {
                    AiStatus::Unsupported
                } else {
                    AiStatus::Failed
                };
                (status, AiSuggestion::default(), Some(err.code))
            }
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let record = AssetAi {
            asset_id: task.asset.clone(),
            status,
            asset_category: suggestion.asset_category,
            summary: suggestion.summary,
            moods: suggestion.moods,
            keywords: suggestion.keywords,
            media_traits: suggestion.media_traits,
            provider_kind: settings.provider_kind,
            model_id: settings.model_id,
            source_fingerprint: file.fingerprint.clone(),
            error_code: error_code.map(str::to_owned),
            analyzed_at: now,
            updated_at: now,
            stale: false,
        };
        // Serialize with clear/config/cancel so cleared records cannot reappear.
        let _queue = self.queue.lock().unwrap();
        if task.cancel.is_cancelled() {
            return Err("ai_cancelled");
        }
        self.db
            .ai_store(record, task.root.clone(), location.relative)
            .map_err(|error| {
                eprintln!("[ai] Could not store analysis: {error:?}");
                "ai_store_failed"
            })?;
        error_code.map_or(Ok(()), Err)
    }

    fn batch_allowed(&self) -> bool {
        self.queue
            .lock()
            .unwrap()
            .batch_allowed((self.editor_active)())
    }

    fn prepare(
        &self,
        asset: &str,
        root: &str,
        audio: bool,
        token: &CancelToken,
    ) -> Result<
        (
            AiLocation,
            source::Source,
            Result<payload::Prepared, Failure>,
        ),
        &'static str,
    > {
        if token.is_cancelled() {
            return Err("ai_cancelled");
        }
        let location = self
            .db
            .ai_location(asset, Some(root))
            .map_err(|_| "ai_offline")?;
        let file = source::Source::open(&location, &self.data_dir).map_err(|_| "ai_offline")?;
        let unchanged = file.fingerprint == location.indexed_fingerprint;
        let prepared = payload::prepare(
            &payload::Source {
                app_data: &self.data_dir,
                path: &file.path,
                thumb_rel_path: if unchanged {
                    location.thumb_rel_path.as_deref()
                } else {
                    None
                },
                media_type: if unchanged && location.media_type != crate::models::MediaType::Other {
                    location.media_type
                } else {
                    crate::media::probe::classify(&file.path).0
                },
                duration_ms: if unchanged {
                    location.duration_ms
                } else {
                    None
                },
                audio_enabled: audio,
                sidecar_dir: self.sidecar_dir.as_deref(),
                stage_root: self.stage_root.as_deref(),
            },
            token,
        );
        Ok((location, file, prepared))
    }
}

pub(super) async fn cancelled(token: &CancelToken) {
    while !token.is_cancelled() {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

fn canceled() -> Failure {
    Failure::new("ai_cancelled", "识别已取消。")
}

const DEFER: &str = "ai_defer_batch";

fn defer() -> Failure {
    Failure::new(DEFER, "批量识别暂缓。")
}
