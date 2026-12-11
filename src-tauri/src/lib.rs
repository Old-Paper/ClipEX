// 职责：crate 根，只声明模块并组装 Tauri Builder。
// 输入：bootstrap::init、dialog 插件（仅供 Rust 侧选目录）与 commands 中的命令。
// 输出：run() 入口与供测试使用的公开模块；不含业务逻辑。
pub mod ai;
pub mod asset_scope;
pub mod billfish;
pub mod bootstrap;
pub mod cancel;
pub mod commands;
pub mod db;
pub mod drag;
pub mod external;
pub mod folders;
pub mod guard;
pub mod hooks;
mod identity;
mod ipc_error;
pub mod mcp;
pub mod media;
mod media_engine;
mod media_smoke;
pub mod models;
pub mod network_proxy;
pub mod portal;
pub mod rights_rules;
pub mod serde_ext;
pub mod settings;
mod single_instance;
#[cfg(all(windows, feature = "sync-smoke"))]
mod stage_b_protocol;
pub mod state;
pub mod sync;
mod system_browser;
mod tray;
mod update;

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(bootstrap::init)
        .on_webview_event(commands::import::on_webview_event)
        .on_window_event(|window, event| {
            use tauri::Manager;
            if window.label() == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                )
            {
                portal::close(window.app_handle());
                if let Some(state) = window.try_state::<state::AppState>() {
                    state.ai.cancel_all();
                }
                if let Some(video) = window.try_state::<commands::video::VideoState>() {
                    video.clear();
                }
            }
            if let tauri::WindowEvent::Focused(focused) = event {
                guard::webview_memory::on_main_focus(window, *focused);
            }
            commands::import::on_window_event(window, event);
            tray::on_window_event(window, event);
        })
        .invoke_handler(tauri::generate_handler![
            commands::ai::ai_get_config,
            commands::ai::ai_save_config,
            commands::ai::ai_clear_key,
            commands::ai::ai_test_connection,
            commands::ai::ai_get_asset,
            commands::ai::ai_recognize,
            commands::ai::ai_clear_asset,
            commands::ai::ai_start_batch,
            commands::ai::ai_control_queue,
            commands::ai::ai_queue_status,
            commands::ai_search::ai_open_preset_console,
            commands::ai_search::ai_list_facets,
            commands::ai_search::ai_search_assets,
            commands::mcp::mcp_get_status,
            commands::mcp::mcp_save_config,
            commands::mcp::mcp_rotate_token,
            commands::mcp::mcp_copy_client_config,
            commands::mcp::mcp_list_batches,
            commands::mcp::mcp_undo_batch,
            commands::media_engine::get_media_engine_health,
            commands::media_engine::refresh_media_engine,
            commands::media_engine::pick_media_engine_executable,
            commands::media_engine::restore_media_engine_defaults,
            commands::health::health_check,
            commands::library::add_root,
            commands::library::remove_root,
            commands::library::list_roots,
            commands::library::list_folders,
            commands::library::list_subfolder_covers,
            commands::folders::create_folder,
            commands::folders::rename_folder,
            commands::folders::move_folder,
            commands::folders::reorder_folder,
            commands::folders::reveal_folder,
            commands::folders::trash_folder,
            commands::folders::trash_assets,
            commands::trash::list_trash,
            commands::trash::restore_trash,
            commands::trash::delete_trash,
            commands::trash::clear_trash,
            commands::library::scan_root,
            commands::media::media_enrichment_status,
            commands::media::prioritize_media_enrichment,
            commands::library::list_asset_cards,
            commands::library::get_preview_path,
            commands::video::begin_video_preview,
            commands::still::prepare_still_preview,
            commands::media_specs::get_asset_media_specs,
            commands::reveal_asset::reveal_asset,
            commands::video::cancel_video_preview,
            commands::library::resolve_asset_path,
            commands::shell::runtime_paths,
            commands::shell::pick_root_folder,
            commands::shell::open_asset_external,
            commands::drag::start_asset_drag,
            commands::drag::copy_assets_to_clipboard,
            commands::import::import_dropped_paths,
            commands::import::import_picked_files,
            commands::metadata::get_asset_detail,
            commands::rights::get_asset_rights,
            commands::rights::save_asset_rights,
            commands::rights::open_asset_source_url,
            commands::metadata::upsert_note,
            commands::metadata::list_tags,
            commands::metadata::backfill_missing_colors,
            commands::onboarding::onboarding_status,
            commands::onboarding::probe_onboarding_environment,
            commands::onboarding::validate_onboarding_directory,
            commands::onboarding::create_onboarding_directory,
            bootstrap::complete_onboarding,
            bootstrap::get_settings,
            bootstrap::update_settings,
            tray::restart_clipex,
            tray::quit_clipex,
            commands::update::get_update_settings,
            commands::update::set_update_preferences,
            commands::update::ignore_update_version,
            commands::update::clear_ignored_update_version,
            commands::update::check_for_updates,
            commands::update::open_update_release_url,
            bootstrap::get_guard_status,
            commands::sync::get_sync_config,
            commands::sync::update_sync_config,
            commands::sync::get_sync_status,
            commands::sync::start_google_oauth,
            commands::sync::cancel_google_oauth,
            commands::sync::disconnect_google_account,
            commands::sync::trigger_sync,
            commands::sync::cancel_sync,
            commands::sync::list_sync_conflicts,
            commands::sync::get_bisync_health,
            commands::sync::prepare_bisync,
            commands::sync::list_sync_media_conflicts,
            commands::sync::resolve_sync_media_conflict,
            commands::portal::portal_sites,
            commands::portal::portal_validate_site,
            commands::portal::portal_state,
            commands::browser_tabs::portal_tab_new,
            commands::browser_tabs::portal_tab_go,
            commands::browser_tabs::portal_tab_suspend_background,
            commands::browser_tabs::portal_activate,
            commands::browser_tabs::portal_resize,
            commands::browser_tabs::portal_navigate,
            commands::browser_tabs::portal_sleep,
            commands::browser_tabs::portal_forget,
            commands::portal::portal_settings,
            commands::portal::portal_archive,
            commands::portal::portal_archive_all,
            commands::sniffer::portal_sniffer_view,
            commands::sniffer::portal_sniffer_clear,
            commands::sniffer::portal_sniffer_download,
            commands::sniffer::portal_direct_download,
            commands::sniffer::portal_sniffer_preview,
            commands::sniffer::portal_sniffer_quick_target,
            commands::portal::portal_discard,
            commands::portal::portal_open_youtube,
            commands::portal::portal_inbox_counts,
            commands::portal::portal_directory_memory,
            commands::portal::portal_clear_directory_memory,
            commands::portal::portal_set_default_directory,
            commands::metadata::edit_assets_recorded,
            commands::metadata::set_asset_copyright_statuses,
            commands::metadata::replay_asset_edits,
            commands::folders::move_assets_recorded,
            commands::folders::replay_asset_moves,
            commands::library::rename_asset,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ClipEX");
    app.run(tray::on_run_event);
}
