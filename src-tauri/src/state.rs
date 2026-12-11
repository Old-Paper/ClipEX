// 职责：定义由 Tauri 托管的全局应用状态。
// 输入：bootstrap 装配好的 AppDb、AppSettings 与 HookBus。
// 输出：AppState（Send + Sync）；不含初始化流程。
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};

use crate::db::AppDb;
use crate::hooks::HookBus;
use crate::media::color::ColorExtractHook;
use crate::models::{AppSettings, IpcError, OnboardingPreferences};

pub struct AppState {
    pub db: Arc<AppDb>,
    color_hook: Arc<ColorExtractHook>,
    pub settings: Arc<RwLock<AppSettings>>,
    pub guard: Arc<crate::guard::Guard>,
    pub(crate) ai: Arc<crate::ai::AiService>,
    pub hooks: HookBus,
    pub sync: Arc<crate::sync::engine::SyncEngine>,
    pub data_dir: PathBuf,
    pub device_id: String,
    pub(crate) media_engine: Arc<crate::media_engine::MediaEngine>,
    pub(crate) sidecar_dir: Option<PathBuf>,
    pub(crate) scan_slot: Arc<Mutex<()>>,
    pub(crate) enrichment: crate::media::EnrichmentQueue,
    pub(crate) import_slot: Arc<Mutex<()>>,
    pub(crate) root_scope: crate::asset_scope::RootScopeHistory,
    pub(crate) drop_grant: crate::commands::import::DropGrant,
}

impl AppState {
    pub fn bind_sync_progress(&self, app: tauri::AppHandle) {
        use tauri::Emitter;
        let progress_app = app.clone();
        self.sync.set_progress_sink(Arc::new(move |progress| {
            let _ = progress_app.emit_to(
                tauri::EventTarget::webview_window("main"),
                "sync-progress",
                progress,
            );
        }));
        self.sync.set_folder_order_sink(Arc::new(move || {
            let _ = app.emit_to(
                tauri::EventTarget::webview_window("main"),
                "folder-order-changed",
                (),
            );
        }));
    }

    pub fn open(
        data_dir: PathBuf,
        sidecar_dir: Option<PathBuf>,
    ) -> Result<Self, crate::models::IpcError> {
        let device_id = crate::identity::load_device_id(&data_dir)?;
        let db = Arc::new(AppDb::open(&data_dir.join(crate::bootstrap::DB_FILE_NAME))?);
        let color_hook = Arc::new(ColorExtractHook::new(
            Arc::clone(&db),
            data_dir.clone(),
            device_id.clone(),
        ));
        let settings = crate::settings::load_at_startup(&data_dir, &db);
        let guard = Arc::new(crate::guard::Guard::new(settings.clone()));
        let ai_guard = guard.clone();
        let settings = Arc::new(RwLock::new(settings));
        let ai_settings = Arc::clone(&settings);
        let media_dir = sidecar_dir.as_ref().map(|p| p.join("media-lgpl"));
        let media_engine = Arc::new(crate::media_engine::MediaEngine::open(&data_dir, media_dir));
        let ai = Arc::new(
            crate::ai::AiService::new(
                db.clone(),
                data_dir.clone(),
                sidecar_dir.clone(),
                move || ai_guard.status().editor_active,
            )
            .with_media_engine(media_engine.clone())
            .with_network_proxy_config(move || {
                crate::network_proxy::effective(&ai_settings.read().unwrap())
            }),
        );
        let sync = crate::sync::engine::SyncEngine::new(
            db.clone(),
            settings.clone(),
            guard.clone(),
            data_dir.clone(),
            sidecar_dir.clone(),
            device_id.clone(),
        );
        let import_slot = sync.order_slot.clone();
        Ok(Self {
            db,
            ai,
            color_hook,
            data_dir,
            device_id,
            media_engine,
            sidecar_dir,
            settings,
            sync: Arc::new(sync),
            guard,
            hooks: HookBus::new(),
            scan_slot: Arc::new(Mutex::new(())),
            enrichment: Default::default(),
            import_slot,
            root_scope: Default::default(),
            drop_grant: Default::default(),
        })
    }

    pub(crate) fn proxy_reader(
        &self,
    ) -> impl Fn() -> crate::models::NetworkProxyConfig + Send + Sync + 'static {
        let settings = Arc::clone(&self.settings);
        move || crate::network_proxy::effective(&settings.read().unwrap())
    }

    pub fn update_settings(&self, requested: AppSettings) -> Result<AppSettings, IpcError> {
        // Writers serialize replacement; sync and update fields have dedicated mutators.
        let mut settings = self.settings.write().unwrap();
        let mut next = settings.clone();
        next.memory_tier = requested.memory_tier;
        next.blacklist_processes = requested.blacklist_processes;
        next.idle_secs = requested.idle_secs;
        next.close_to_tray = requested.close_to_tray;
        next.ignore_sidecar_files = requested.ignore_sidecar_files;
        if let Some(mut proxy) = requested.network_proxy {
            proxy.extra = next
                .network_proxy
                .as_ref()
                .map(|p| p.extra.clone())
                .unwrap_or_default();
            crate::network_proxy::normalize_update(&mut proxy)?;
            next.network_proxy = Some(proxy);
        }
        let saved = crate::settings::save(&self.data_dir, &next)?;
        self.guard.reconfigure(saved.clone());
        *settings = saved.clone();
        Ok(saved)
    }

    pub fn complete_onboarding(
        &self,
        preferences: Option<OnboardingPreferences>,
    ) -> Result<(), IpcError> {
        let mut settings = self.settings.write().unwrap();
        let mut next = settings.clone();
        next.onboarding_completed = true;
        if let Some(preferences) = preferences {
            next.close_to_tray = preferences.close_to_tray;
            next.ignore_sidecar_files = preferences.ignore_sidecar_files;
        }
        if next != *settings {
            *settings = crate::settings::save(&self.data_dir, &next)?;
        }
        Ok(())
    }

    pub fn register_color_hook(&mut self) {
        self.hooks.subscribe(self.color_hook.clone());
    }

    pub fn backfill_missing_colors(
        &self,
        limit: Option<u32>,
        cancel: &crate::cancel::CancelToken,
    ) -> Result<u32, IpcError> {
        let _slot = self
            .scan_slot
            .try_lock()
            .map_err(|_| IpcError::new("scan_busy", "A scan or color backfill is running."))?;
        self.color_hook.backfill(limit, cancel)
    }
}
