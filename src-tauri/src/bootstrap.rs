// 职责：启动期装配——定位本地应用数据目录、打开并迁移数据库、托管 AppState、恢复 asset scope。
// 输入：Tauri App 句柄（路径解析器、asset 协议 scope）。
// 输出：已 manage 的 AppState 与已验证挂载根的运行时放行；迁移失败返回错误，应用不开放 IPC。
use tauri::{App, AppHandle, Manager, State, Webview};

use crate::{
    commands::library::run_blocking,
    models::{AppSettings, GuardStatus, IpcError, OnboardingPreferences},
    state::AppState,
};

#[path = "public_witness.rs"]
pub(crate) mod public_witness;

pub const DB_FILE_NAME: &str = "library.db";

pub fn init(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    if let Err(err) = crate::guard::job::lower_priority() {
        eprintln!("warning: ClipEX could not lower process priority: {err}");
    }
    let mut isolation = crate::media_smoke::requested()?;
    let network_smoke = isolation
        .as_ref()
        .is_some_and(|paths| paths.network.is_some());
    #[cfg(all(windows, feature = "sync-smoke"))]
    let stage_b = if std::env::var_os("CLIPEX_STAGE_B_SMOKE").is_some_and(|flag| flag == "1") {
        let paths = isolation
            .as_ref()
            .ok_or("Stage B requires an isolated temporary directory")?;
        Some(crate::sync::stage_b_fixture::Fixture::checked(
            &paths.data,
            &paths.webview,
        )?)
    } else {
        None
    };
    #[cfg(all(windows, feature = "sync-smoke"))]
    let sync_smoke = stage_b.is_some();
    #[cfg(not(all(windows, feature = "sync-smoke")))]
    let sync_smoke = false;
    let witness = public_witness::requested(isolation.as_ref())?;
    if sync_smoke && (witness.is_some() || crate::portal::phase4_fixture::requested()) {
        return Err("Stage B smoke cannot be combined with other fixtures".into());
    }
    if crate::portal::phase4_fixture::requested() && isolation.is_none() {
        return Err("Phase 4 requires an isolated temporary directory".into());
    }
    let ai_smoke = std::env::var_os("CLIPEX_AI_SMOKE").is_some_and(|flag| flag == "1");
    let mcp_smoke = std::env::var_os("CLIPEX_MCP_SMOKE").is_some_and(|flag| flag == "1");
    if mcp_smoke && isolation.is_none() {
        return Err("MCP smoke requires an isolated temporary directory".into());
    }
    if ai_smoke && isolation.is_none() {
        return Err("AI smoke requires an isolated temporary directory".into());
    }
    crate::single_instance::init(app, isolation.as_ref())?;
    let data_dir = match &isolation {
        Some(paths) => paths.data.clone(),
        None => app.path().app_local_data_dir()?,
    };
    let sidecar_dir = app
        .path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("sidecar"));
    let mut state = AppState::open(data_dir.clone(), sidecar_dir)?;
    #[cfg(all(windows, feature = "sync-smoke"))]
    if let Some(fixture) = stage_b {
        fixture.install(&mut state)?;
    }
    if let Some(w) = &witness {
        // The validated empty DB gets exactly one empty test mount, never a real user library.
        state.db.add_root(&w.library, &data_dir)?;
        let mut settings = state.settings.read().unwrap().clone();
        settings.close_to_tray = false;
        // Explicit direct mode in the empty profile, not the actual user's Windows proxy configuration.
        settings.network_proxy = Some(crate::models::NetworkProxyConfig {
            mode: crate::models::ProxyMode::Direct,
            ..Default::default()
        });
        state.update_settings(settings)?;
    }
    let portal = crate::portal::Portal::new(
        data_dir,
        isolation.is_some() && witness.is_none() && !network_smoke,
        witness.as_ref(),
        state.proxy_reader(),
    )?;
    let portal_smoke = portal.config.mock.is_some() || portal.config.phase4_fixture.is_some();
    app.manage(portal);
    if let Some(paths) = &isolation {
        let stage_root = paths
            .data
            .parent()
            .ok_or("Missing isolated root")?
            .join("clipex_ai_stage");
        std::sync::Arc::get_mut(&mut state.ai)
            .ok_or("AI state already shared")?
            .restrict_to_local(stage_root);
    }
    state.register_color_hook();
    state
        .hooks
        .subscribe(std::sync::Arc::new(crate::sync::engine::SyncIdleHook(
            state.sync.clone(),
        )));
    state
        .hooks
        .subscribe(std::sync::Arc::new(HistoricalImportNotice(
            app.handle().clone(),
        )));
    state
        .hooks
        .subscribe(std::sync::Arc::new(crate::billfish::HistoricalJobs::new(
            app.handle().clone(),
        )));
    state.bind_sync_progress(app.handle().clone());
    match crate::commands::video::VideoState::open(&state) {
        Ok(video) => {
            app.manage(video);
        }
        Err(_) => eprintln!("ClipEX: video preview engine unavailable"),
    }
    app.asset_protocol_scope()
        .forbid_directory(state.data_dir.join(crate::mcp::PRIVATE_DIR), true)?;
    app.manage(state);
    app.manage(crate::update::UpdateService::new(isolation.is_some()));
    if let Some(paths) = &isolation {
        std::fs::create_dir_all(paths.data.join("thumbs"))?;
        app.asset_protocol_scope()
            .allow_directory(paths.data.join("thumbs"), true)?;
    }
    app.state::<AppState>()
        .root_scope
        .track_grants(&app.asset_protocol_scope());
    restore_asset_scope(app);
    let window = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("missing main window configuration")?;
    let mut builder = tauri::WebviewWindowBuilder::from_config(app, window)?;
    if let Some(paths) = &isolation {
        builder = builder.data_directory(paths.webview.clone());
    }
    if let Some(witness) = witness {
        // Keep the validated directories pinned; remove the global override before either WebView exists.
        std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER");
        app.manage(witness);
    }
    if portal_smoke || ai_smoke || mcp_smoke || sync_smoke {
        // Explicit UserDataFolder values must not inherit the process-wide override.
        std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER");
        let debug_arg = if sync_smoke {
            String::new() // The isolated Stage B harness does not listen on a network port.
        } else {
            let port = std::env::var("CLIPEX_HOST_SMOKE_CDP")?.parse::<u16>()?;
            if port < 1024 {
                return Err("Invalid host smoke CDP port".into());
            }
            format!("--remote-debugging-port={port} ")
        };
        builder = builder.additional_browser_args(&format!(
            "{debug_arg}--disable-background-networking --no-first-run \
             --proxy-server=http://127.0.0.1:1 --proxy-bypass-list=<-loopback>;tauri.localhost;ipc.localhost;asset.localhost;127.0.0.1 \
             --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
        ));
    } else {
        let tier = app.state::<AppState>().settings.read().unwrap().memory_tier;
        builder =
            builder.additional_browser_args(&crate::guard::webview_memory::main_browser_args(tier));
    }
    let mcp =
        crate::mcp::McpService::for_app(&app.state::<AppState>(), app.handle().clone(), mcp_smoke);
    app.manage(mcp);
    app.manage(crate::commands::onboarding::OnboardingStatus {
        onboarding_suppressed: isolation.is_some(),
    });
    let main_window = builder.build()?;
    #[cfg(all(windows, feature = "sync-smoke"))]
    if sync_smoke {
        let root = isolation
            .as_ref()
            .and_then(|paths| paths.data.parent())
            .ok_or("Missing Stage B protocol root")?;
        crate::stage_b_protocol::start(main_window, root)?;
    }
    #[cfg(not(all(windows, feature = "sync-smoke")))]
    let _ = main_window;
    let network_profile = isolation
        .as_ref()
        .filter(|_| network_smoke)
        .map(|p| p.webview.clone());
    crate::tray::init(app.handle(), network_profile)?;
    if let Some(pins) = isolation.as_mut().and_then(|paths| paths.network.take()) {
        app.manage(pins);
    }
    let state = app.state::<AppState>();
    state.guard.start(state.hooks.clone())?;
    crate::media::live_queue::LiveMedia::init(app.handle());
    Ok(())
}

struct HistoricalImportNotice(AppHandle);

impl crate::hooks::HookSubscriber for HistoricalImportNotice {
    fn on_historical_metadata_imported(&self) {
        use tauri::Emitter;
        if let Err(err) = self.0.emit_to(
            tauri::EventTarget::webview_window("main"),
            "historical-metadata-imported",
            (),
        ) {
            eprintln!("ClipEX: historical metadata notification failed: {err}");
        }
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, IpcError> {
    Ok(crate::sync::config::settings_view(
        state.settings.read().unwrap().clone(),
    ))
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    settings: AppSettings,
) -> Result<AppSettings, IpcError> {
    run_blocking(app, move |state| {
        state
            .update_settings(settings)
            .map(crate::sync::config::settings_view)
    })
    .await
}

#[tauri::command]
pub async fn complete_onboarding(
    window: Webview,
    app: AppHandle,
    preferences: Option<OnboardingPreferences>,
) -> Result<(), IpcError> {
    if window.label() != "main" || window.window().label() != "main" {
        return Err(IpcError::new("forbidden", "仅主窗口可保存首次引导。"));
    }
    run_blocking(app, move |state| state.complete_onboarding(preferences)).await
}

#[tauri::command]
pub fn get_guard_status(state: State<'_, AppState>) -> Result<GuardStatus, IpcError> {
    Ok(state.guard.status())
}

/// Offline, moved or tampered roots are skipped so one bad mount never blocks startup;
/// they become previewable again after a successful rescan re-validates them.
fn restore_asset_scope(app: &App) {
    let state = app.state::<AppState>();
    let scope = app.asset_protocol_scope();
    match crate::asset_scope::allow_mounted_roots(&state.db, &state.data_dir, &scope) {
        Ok(report) => {
            for (root_id, code) in report.skipped {
                eprintln!("asset scope: skipped root {root_id}: {code}");
            }
        }
        Err(err) => eprintln!("asset scope: restore failed: {}", err.code),
    }
}
