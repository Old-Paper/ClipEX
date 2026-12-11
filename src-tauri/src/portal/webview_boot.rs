// 职责：验证专属数据目录，启动环境、控制器和初始化脚本。
// 输入：宿主 HWND、隔离配置与当前会话代数。
// 输出：成功初始化的原生视图，或保留真实错误码的分阶段诊断。
use std::{
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
    ProcessFailedEventHandler,
};
use windows::core::{Interface, PCWSTR};

use super::{
    child_builder,
    child_security::{event, Hooks},
    webview_filter::read_text,
    wide, Context,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, io, issue, warning},
        lifecycle, url_policy,
    },
};

fn redirected_profile() -> PortalDiagnostic {
    issue(
        "profile_policy",
        "profile_redirected",
        "WebView2 数据目录被重定向。请检查系统策略和环境变量。",
    )
}

fn prepare_profile(profile: &Path) -> Result<PathBuf, PortalDiagnostic> {
    std::fs::create_dir_all(profile).map_err(|error| io("profile_create", error))?;
    let metadata =
        std::fs::symlink_metadata(profile).map_err(|error| io("profile_metadata", error))?;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(issue(
            "profile_policy",
            "profile_not_direct",
            "独立浏览器数据目录必须为普通目录。",
        ));
    }
    let expected = profile
        .canonicalize()
        .map_err(|error| io("profile_canonicalize", error))?;
    if let Some(override_dir) = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER") {
        let actual = PathBuf::from(override_dir)
            .canonicalize()
            .map_err(|error| io("profile_override_canonicalize", error))?;
        if actual != expected {
            return Err(redirected_profile());
        }
    }
    Ok(expected)
}

fn verify_profile(
    environment: &ICoreWebView2Environment,
    expected_profile: &Path,
) -> Result<(), PortalDiagnostic> {
    let inspect: ICoreWebView2Environment7 = environment
        .cast()
        .map_err(|error| hresult("profile_runtime_interface", error))?;
    let actual = read_text(|raw| unsafe { inspect.UserDataFolder(raw) })
        .map_err(|error| hresult("profile_runtime_path", error))?;
    if actual.is_empty() {
        return Err(issue(
            "profile_runtime_path",
            "missing_profile",
            "WebView2 未返回有效的数据目录。",
        ));
    }
    // WebView2 can override options through a system policy; reject this before any controller.
    let actual = PathBuf::from(actual)
        .canonicalize()
        .map_err(|error| io("profile_runtime_canonicalize", error))?;
    if actual != expected_profile {
        return Err(redirected_profile());
    }
    Ok(())
}

pub(in crate::portal) fn create(ctx: Context) -> Result<(), PortalDiagnostic> {
    let (proxy, wait_pid) = url_policy::prepare_browser_route(&ctx.config, ctx.generation)?;
    let expected_profile = prepare_profile(&ctx.config.profile)?;
    if let Some(old_pid) = wait_pid.filter(|pid| url_policy::process_alive(*pid)) {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                url_policy::wait_process_exit(old_pid, std::time::Duration::from_millis(2500));
            })
            .await;
            let app = ctx.app.clone();
            let _ = app.run_on_main_thread(move || {
                if !lifecycle::current(&ctx) {
                    lifecycle::closed(&ctx);
                    return;
                }
                if let Err(diagnostic) = start_environment(ctx.clone(), expected_profile, proxy) {
                    child_builder::failed(ctx, diagnostic);
                }
            });
        });
        return Ok(());
    }
    start_environment(ctx, expected_profile, proxy)
}

fn start_environment(
    ctx: Context,
    expected_profile: PathBuf,
    proxy: String,
) -> Result<(), PortalDiagnostic> {
    let path = wide(&ctx.config.profile);
    let options = CoreWebView2EnvironmentOptions::default();
    let mut args = format!(
        "--disable-background-networking --disable-component-update --disable-sync --no-first-run {proxy}"
    );
    if let Some(port) = ctx.config.smoke_cdp_port {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    unsafe {
        options.set_additional_browser_arguments(args);
        options.set_exclusive_user_data_folder_access(true);
        options.set_are_browser_extensions_enabled(false);
    }
    let callback = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            if !lifecycle::current(&ctx) {
                lifecycle::closed(&ctx);
                return Ok(());
            }
            let outcome = result
                .map_err(|error| hresult("environment_create", error))
                .and_then(|()| {
                    let env = environment.ok_or_else(|| {
                        issue(
                            "environment_create",
                            "missing_environment",
                            "WebView2 未返回浏览器环境。",
                        )
                    })?;
                    verify_profile(&env, &expected_profile)?;
                    child_builder::schedule(ctx.clone(), env)
                });
            if let Err(diagnostic) = outcome {
                child_builder::failed(ctx.clone(), diagnostic);
            }
            Ok(())
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(path.as_ptr()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &callback,
        )
    }
    .map_err(|error| hresult("environment_create", error))
}

pub(super) unsafe fn monitor_process(
    view: &ICoreWebView2,
    ctx: Context,
    hooks: &mut Hooks,
) -> Result<(), PortalDiagnostic> {
    let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| unsafe {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            match args.ProcessFailedKind(&mut kind) {
                Ok(())
                    if matches!(
                        kind,
                        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                            | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                            | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                    ) =>
                {
                    lifecycle::browser_failed(
                        &ctx,
                        issue(
                            "browser_process",
                            "browser_process_exited",
                            "WebView2 浏览器进程已退出。请重试。",
                        ),
                    );
                }
                Err(error) => {
                    lifecycle::browser_failed(&ctx, hresult("browser_process_kind", error))
                }
                _ => {}
            }
        }
        Ok(())
    }));
    event!(hooks, view, add_ProcessFailed, remove_ProcessFailed, failed);
    Ok(())
}
