// 职责：协调显式语义扩写、本地检索及预设控制台安全外开。
// 输入：分页筛选、显式模式与用户输入短句；网络阶段不读取素材数据。
// 输出：分页结果与降级标志；隔离测试实例禁止外开浏览器。
use crate::models::{AiProviderPreset, AiSearchMode, AiSearchRequest, AiSearchResult, IpcError};

use super::{presets, search_expand, AiService};

impl AiService {
    pub(crate) fn open_preset_console(&self, preset: AiProviderPreset) -> Result<(), IpcError> {
        if self.stage_root.is_some() {
            return Err(IpcError::new("forbidden", "隔离验证不打开外部浏览器。"));
        }
        let url = presets::console_url(preset)
            .ok_or_else(|| IpcError::new("no_preset_console", "此预设没有官方密钥控制台。"))?;
        crate::external::open_https_url(url)
    }

    pub async fn search_assets(
        &self,
        mut request: AiSearchRequest,
    ) -> Result<AiSearchResult, IpcError> {
        let mut degraded = false;
        request.expansion = match request.mode {
            AiSearchMode::Local => request.expansion.map(search_expand::clean_expansion),
            AiSearchMode::Semantic => {
                let query = request.query.search_text.as_deref().unwrap_or("").trim();
                if query.is_empty() {
                    None
                } else {
                    // Collapse concurrent requests behind the same expansion cache. Do not queue
                    // indefinitely behind a slow remote endpoint; every caller has a deadline.
                    let expansion = tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        self.expand_query(query),
                    )
                    .await;
                    match expansion {
                        Ok(Ok(value)) => Some(value),
                        _ => {
                            degraded = true;
                            None
                        }
                    }
                }
            }
        };
        let db = self.db.clone();
        let mut result = tokio::task::spawn_blocking(move || db.search_ai_assets(request))
            .await
            .map_err(|_| IpcError::new("worker_failed", "本地搜索任务未能完成。"))??;
        result.degraded = degraded;
        Ok(result)
    }

    async fn expand_query(
        &self,
        query: &str,
    ) -> Result<crate::models::AiExpansion, super::Failure> {
        let _dispatch = self.search_dispatch.lock().await;
        let (endpoint, key) = self.connection(&self.settings.lock().unwrap())?;
        search_expand::expand(
            &endpoint,
            self.network_proxy_config.as_ref(),
            key.as_ref().map(|key| key.as_str()),
            query,
            &self.expansions,
        )
        .await
    }
}
