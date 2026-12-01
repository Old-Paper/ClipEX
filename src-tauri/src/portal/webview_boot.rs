// 职责：验证专属数据目录，启动环境、控制器和初始化脚本。
// 输入：宿主 HWND、隔离配置与当前会话代数。
// 输出：成功初始化的原生视图，或保留真实错误码的分阶段诊断。
use std::{
    cell::RefCell,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::Foundation::HWND,
};

use super::{
    close_controller,
    webview_filter::{read_text, CLEANUP},
    webview_host::Host,
    wide, Context, Native,
};
use crate::{
    models::PortalDiagnostic,
    portal::{
        diagnostics::{hresult, io, issue},
        lifecycle, webview_proxy,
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

// Keep the in-progress Native on the STA, out of COM's completion handler: this
// permits synchronous cancellation even if WebView2 never invokes the handler.
thread_local! {
    static STARTUP: RefCell<Option<(u64, Native)>> = const { RefCell::new(None) };
    static PENDING_HOST: RefCell<Option<(u64, Host)>> = const { RefCell::new(None) };
}

pub(in crate::portal) fn cancel_startup() {
    let pending = STARTUP.with_borrow_mut(Option::take);
    let host = PENDING_HOST.with_borrow_mut(Option::take);
    // Close and HWND destruction can reenter Windows. Release both TLS borrows first.
    drop(pending);
    drop(host);
}

fn take_pending<T>(
    slot: &'static std::thread::LocalKey<RefCell<Option<(u64, T)>>>,
    generation: u64,
) -> Option<T> {
    slot.with_borrow_mut(|pending| {
        if pending.as_ref().is_some_and(|(id, _)| *id == generation) {
            pending.take().map(|(_, native)| native)
        } else {
            None
        }
    })
}

fn load_script(native: Native, ctx: Context) -> Result<(), PortalDiagnostic> {
    let generation = ctx.generation;
    if !lifecycle::still_starting(generation) {
        return Ok(());
    }
    let view = native.view.clone();
    let probe = crate::portal::sniffer::native::script(&native.sniffer_token);
    let previous = STARTUP.with_borrow_mut(|pending| pending.replace((generation, native)));
    drop(previous);
    let callback =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            let Some(native) = take_pending(&STARTUP, generation) else {
                return Ok(());
            };
            if !lifecycle::still_starting(ctx.generation) {
                return Ok(()); // Native::drop closes the stale controller.
            }
            let outcome = result
                .map_err(|error| hresult("init_script", error))
                .and_then(|()| {
                    if id.is_empty() {
                        Err(issue(
                            "init_script",
                            "missing_script_id",
                            "WebView2 未返回初始化脚本标识。",
                        ))
                    } else {
                        Ok(native)
                    }
                });
            lifecycle::ready(&ctx, outcome);
            Ok(())
        }));
    let script: Vec<u16> = format!("{CLEANUP};\n{probe}").encode_utf16().chain([0]).collect();
    if let Err(error) =
        unsafe { view.AddScriptToExecuteOnDocumentCreated(PCWSTR(script.as_ptr()), &callback) }
    {
        drop(take_pending(&STARTUP, generation));
        return Err(hresult("init_script", error));
    }
    Ok(())
}

fn load_controller(
    environment: ICoreWebView2Environment,
    expected_profile: &Path,
    parent: HWND,
    ctx: Context,
) -> Result<(), PortalDiagnostic> {
    verify_profile(&environment, expected_profile)?;
    let host = Host::create(parent)?;
    let hwnd = host.hwnd();
    let generation = ctx.generation;
    drop(PENDING_HOST.with_borrow_mut(|pending| pending.replace((generation, host))));
    let env = environment.clone();
    let callback =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, value| {
            let host = take_pending(&PENDING_HOST, generation);
            if host.is_none() || !lifecycle::still_starting(generation) {
                if let Some(controller) = value {
                    close_controller(&controller);
                }
                return Ok(());
            }
            if let Err(error) = result {
                if let Some(controller) = value {
                    close_controller(&controller);
                }
                lifecycle::ready(&ctx, Err(hresult("controller_create", error)));
                return Ok(());
            }
            let Some(controller) = value else {
                lifecycle::ready(
                    &ctx,
                    Err(issue(
                        "controller_create",
                        "missing_controller",
                        "WebView2 未返回网页控制器。",
                    )),
                );
                return Ok(());
            };
            let outcome = unsafe { Native::attach(controller, env.clone(), &ctx, host.unwrap()) }
                .and_then(|native| load_script(native, ctx.clone()));
            if let Err(diagnostic) = outcome {
                lifecycle::ready(&ctx, Err(diagnostic));
            }
            Ok(())
        }));
    if let Err(error) = unsafe { environment.CreateCoreWebView2Controller(hwnd, &callback) } {
        drop(take_pending(&PENDING_HOST, generation));
        return Err(hresult("controller_create", error));
    }
    Ok(())
}

pub(in crate::portal) fn create(parent: HWND, ctx: Context) -> Result<(), PortalDiagnostic> {
    let proxy = webview_proxy::arguments(&ctx.config)?;
    let expected_profile = prepare_profile(&ctx.config.profile)?;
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
            if !lifecycle::still_starting(ctx.generation) {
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
                    load_controller(env, &expected_profile, parent, ctx.clone())
                });
            if let Err(diagnostic) = outcome {
                lifecycle::ready(&ctx, Err(diagnostic));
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
