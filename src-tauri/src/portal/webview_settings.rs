// 职责：配置隔离 WebView2 的宿主能力、输入和界面限制。
// 输入：当前原生 WebView2 与隔离测试开关。
// 输出：已收紧设置，或可诊断的初始化失败。
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::Interface;

use crate::{models::PortalDiagnostic, portal::diagnostics::hresult};

pub(super) unsafe fn configure_settings(
    view: &ICoreWebView2,
    smoke: bool,
) -> Result<(), PortalDiagnostic> {
    let settings = view
        .Settings()
        .map_err(|error| hresult("settings", error))?;
    settings
        .SetIsWebMessageEnabled(true)
        .map_err(|error| hresult("enable_sniffer_messages", error))?;
    settings
        .SetAreHostObjectsAllowed(false)
        .map_err(|error| hresult("disable_host_objects", error))?;
    settings
        .SetAreDefaultScriptDialogsEnabled(false)
        .map_err(|error| hresult("disable_script_dialogs", error))?;
    settings
        .SetAreDefaultContextMenusEnabled(false)
        .map_err(|error| hresult("disable_context_menus", error))?;
    settings
        .SetAreDevToolsEnabled(smoke)
        .map_err(|error| hresult("dev_tools", error))?;
    settings
        .SetIsStatusBarEnabled(false)
        .map_err(|error| hresult("disable_status_bar", error))?;
    let keyboard: ICoreWebView2Settings3 = settings
        .cast()
        .map_err(|error| hresult("keyboard_settings_interface", error))?;
    keyboard
        .SetAreBrowserAcceleratorKeysEnabled(false)
        .map_err(|error| hresult("disable_browser_accelerators", error))?;
    let form: ICoreWebView2Settings4 = settings
        .cast()
        .map_err(|error| hresult("form_settings_interface", error))?;
    form.SetIsPasswordAutosaveEnabled(false)
        .map_err(|error| hresult("disable_password_autosave", error))?;
    form.SetIsGeneralAutofillEnabled(false)
        .map_err(|error| hresult("disable_autofill", error))
}
