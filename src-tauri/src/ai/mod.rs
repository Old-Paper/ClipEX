// 职责：组装本地 AI 服务并暴露显式配置、识别和队列控制入口。
// 输入：私有数据路径、单写者数据库、剪辑软件检测、网络代理设置与用户动作。
// 输出：脱敏 IPC 视图；不会从启动、浏览或扫描入口发起识别。
mod category_guard;
mod config;
pub(crate) mod mcp_queue;
pub use presets::console_url as preset_console_url;
mod payload;
mod presets;
mod prompt;
mod provider;
mod queue;
mod search;
mod search_expand;
pub(crate) mod search_local;
mod secret;
mod settings_store;
mod source;
mod transport;
mod worker;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use tokio::sync::Semaphore;

use crate::{
    db::AppDb,
    media_engine::MediaEngine,
    models::{
        AiConfig, AiConfigUpdate, AiConfigView, AiConnectionResult, AiQueueAction, AiQueueView,
        AssetAi, IpcError, NetworkProxyConfig,
    },
};
use queue::{Queue, Task};
use transport::Failure;

type ProxyConfigReader = dyn Fn() -> NetworkProxyConfig + Send + Sync;

pub struct AiService {
    db: Arc<AppDb>,
    data_dir: PathBuf,
    media_engine: Arc<MediaEngine>,
    stage_root: Option<PathBuf>,
    editor_active: Box<dyn Fn() -> bool + Send + Sync>,
    network_proxy_config: Box<ProxyConfigReader>,
    settings: Mutex<AiConfig>,
    queue: Mutex<Queue>,
    queue_changed: tokio::sync::Notify,
    probe: Mutex<Option<crate::cancel::CancelToken>>,
    single: Semaphore,
    expansions: search_expand::ExpansionCache,
    search_dispatch: tokio::sync::Mutex<()>,
}

impl AiService {
    pub fn new(
        db: Arc<AppDb>,
        data_dir: PathBuf,
        sidecar_dir: Option<PathBuf>,
        editor_active: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        let settings = settings_store::load(&data_dir);
        let media_engine = Arc::new(MediaEngine::open(&data_dir, sidecar_dir));
        Self {
            db,
            data_dir,
            media_engine,
            stage_root: None,
            editor_active: Box::new(editor_active),
            network_proxy_config: Box::new(NetworkProxyConfig::default),
            settings: Mutex::new(settings),
            queue: Mutex::new(Queue::default()),
            queue_changed: tokio::sync::Notify::new(),
            probe: Mutex::new(None),
            single: Semaphore::new(1),
            expansions: Default::default(),
            search_dispatch: Default::default(),
        }
    }

    pub(crate) fn with_media_engine(mut self, engine: Arc<MediaEngine>) -> Self {
        self.media_engine = engine;
        self
    }

    pub(crate) fn with_network_proxy_config(
        mut self,
        read: impl Fn() -> NetworkProxyConfig + Send + Sync + 'static,
    ) -> Self {
        self.network_proxy_config = Box::new(read);
        self
    }

    /// Restrict an isolated test instance; this can only tighten outbound validation.
    pub fn restrict_to_local(&mut self, stage_root: PathBuf) {
        self.stage_root = Some(stage_root);
    }

    pub fn config_view(&self) -> Result<AiConfigView, IpcError> {
        Ok(settings_store::view(
            &self.data_dir,
            &self.settings.lock().unwrap(),
        )?)
    }

    pub fn save_config(&self, update: AiConfigUpdate) -> Result<AiConfigView, IpcError> {
        let mut settings = self.settings.lock().unwrap();
        self.cancel_all();
        let saved =
            settings_store::save(&self.data_dir, &settings, update, self.stage_root.is_some());
        *settings = match saved {
            Ok(actual) => actual,
            Err(err) => {
                // The configuration file may already have been committed when DPAPI failed.
                *settings = settings_store::load(&self.data_dir);
                return Err(err.into());
            }
        };
        Ok(settings_store::view(&self.data_dir, &settings)?)
    }

    pub fn clear_key(&self) -> Result<AiConfigView, IpcError> {
        let settings = self.settings.lock().unwrap();
        self.cancel_all();
        secret::clear(&self.data_dir)?;
        Ok(settings_store::view(&self.data_dir, &settings)?)
    }

    pub async fn probe(self: &Arc<Self>) -> Result<AiConnectionResult, IpcError> {
        let _permit = self.single.try_acquire().map_err(|_| busy())?;
        let cancel = crate::cancel::CancelToken::new();
        let (endpoint, key) = {
            let settings = self.settings.lock().unwrap();
            let connection = self.connection(&settings)?;
            *self.probe.lock().unwrap() = Some(cancel.clone());
            connection
        };
        let start = Instant::now();
        let result = tokio::select! {
            biased;
            _ = worker::cancelled(&cancel) => Err(Failure::new("ai_cancelled", "连接测试已取消。")),
            result = provider::probe(
                &endpoint,
                self.network_proxy_config.as_ref(),
                key.as_ref().map(|k| k.as_str()),
            ) => result,
        };
        self.probe.lock().unwrap().take();
        result?;
        Ok(AiConnectionResult {
            latency_ms: u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX),
        })
    }

    pub fn get_asset(
        &self,
        asset_id: &str,
        root_id: Option<&str>,
    ) -> Result<Option<AssetAi>, IpcError> {
        let mut result = self.db.ai_read(asset_id, root_id)?;
        if let Some(record) = &mut result {
            record.stale = self
                .db
                .ai_location(asset_id, root_id)
                .ok()
                .and_then(|location| source::Source::open(&location, &self.data_dir).ok())
                .is_none_or(|file| file.fingerprint != record.source_fingerprint);
        }
        Ok(result)
    }

    pub fn recognize(
        self: &Arc<Self>,
        asset_id: String,
        root_id: Option<String>,
    ) -> Result<AiQueueView, IpcError> {
        let settings = self.settings.lock().unwrap();
        self.connection(&settings)?;
        let location = self.db.ai_location(&asset_id, root_id.as_deref())?;
        self.queue
            .lock()
            .unwrap()
            .enqueue(Task::new(asset_id, location.root.root_id, true));
        self.kick();
        Ok(self.queue_view())
    }

    pub fn start_batch(self: &Arc<Self>, root_id: String) -> Result<AiQueueView, IpcError> {
        let settings = self.settings.lock().unwrap();
        self.connection(&settings)?;
        drop(settings);
        let assets = source::candidates(&self.db, &self.data_dir, &root_id)?;
        let settings = self.settings.lock().unwrap();
        self.connection(&settings)?;
        self.queue.lock().unwrap().start(root_id, assets)?;
        self.kick();
        Ok(self.queue_view())
    }

    pub fn control(self: &Arc<Self>, action: AiQueueAction) -> Result<AiQueueView, IpcError> {
        let settings = self.settings.lock().unwrap();
        if matches!(action, AiQueueAction::Resume) {
            self.connection(&settings)?;
        }
        self.queue.lock().unwrap().control(action);
        self.kick();
        Ok(self.queue_view())
    }

    pub fn queue_view(&self) -> AiQueueView {
        self.queue.lock().unwrap().view((self.editor_active)())
    }

    pub fn clear_asset(&self, asset_id: &str, root_id: Option<&str>) -> Result<(), IpcError> {
        // Validate membership before mutating work, including offline indexed entries.
        if self.db.ai_read(asset_id, root_id)?.is_none() {
            self.db.ai_location(asset_id, root_id)?;
        }
        let mut queue = self.queue.lock().unwrap();
        queue.cancel_asset(asset_id);
        self.queue_changed.notify_one();
        self.db.ai_delete(asset_id, root_id)
    }

    pub(crate) fn cancel_all(&self) {
        self.queue.lock().unwrap().cancel_all();
        self.queue_changed.notify_one();
        if let Some(cancel) = &*self.probe.lock().unwrap() {
            cancel.cancel();
        }
    }

    fn connection(
        &self,
        settings: &AiConfig,
    ) -> Result<(config::Endpoint, Option<zeroize::Zeroizing<String>>), Failure> {
        settings_store::connection(&self.data_dir, settings, self.stage_root.is_some())
    }

    fn kick(self: &Arc<Self>) {
        let mut q = self.queue.lock().unwrap();
        self.queue_changed.notify_one();
        if q.running || !q.waiting() {
            return;
        }
        q.running = true;
        let service = self.clone();
        tauri::async_runtime::spawn(service.run());
    }
}

impl From<Failure> for IpcError {
    fn from(error: Failure) -> Self {
        IpcError::new(error.code, error.message)
    }
}

fn busy() -> IpcError {
    IpcError::new("ai_busy", "AI 正在处理另一项任务。")
}
