// 职责：验证原生下载，分配私有暂存并触发受限证书捕获。
// 输入：当前页面、下载操作、导航追踪器和传输池。
// 输出：已接管的媒体/证书下载，或保持安全取消。
use std::{os::windows::ffi::OsStrExt, path::Path, sync::Arc};

use tauri::{AppHandle, Manager};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::PCWSTR;

use super::super::{
    webview_filter::{allowed_page, read_text},
    webview_pixabay,
};
use super::{webpage::clean, Context, DownloadNavigation, Downloads, MAX_BYTES};
use crate::models::{MediaType, PortalChange, CERTIFICATE_MAX_BYTES};
use crate::portal::{
    self,
    certificate::{self, CertificateError},
    metadata, pixabay_auto,
    transfer::{FinishedDownload, PageMetadata},
    url_policy,
};

pub(super) fn warn_size(app: &AppHandle) {
    portal::notify(
        app,
        PortalChange {
            notice: Some(CertificateError::TooLarge.ipc().message),
            ..Default::default()
        },
    );
}

pub(super) fn accept(
    ctx: &Context,
    downloads: &Downloads,
    navigation: &DownloadNavigation,
    view: &ICoreWebView2,
    args: &ICoreWebView2DownloadStartingEventArgs,
) -> windows::core::Result<()> {
    // Always suppress WebView2's download UI and fail closed if no private path is installed.
    unsafe {
        args.SetCancel(true)?;
        args.SetHandled(true)?;
    }
    let Some((site, page_url)) = portal::lifecycle::download_source(ctx.generation) else {
        return Ok(());
    };
    let Some(source) = allowed_page(&ctx.config, &page_url) else {
        return Ok(());
    };
    if matches!(site.id.as_str(), "pinterest" | "myinstants") && ctx.config.mock.is_none() {
        return Ok(());
    }
    let Some(seq) = portal::lifecycle::document_seq(ctx.generation) else {
        return Ok(());
    };
    let operation = unsafe { args.DownloadOperation()? };
    let uri = read_text(|raw| unsafe { operation.Uri(raw) })?;
    if !url_policy::download(&ctx.config, &source, &uri) {
        return Ok(());
    }
    let live = read_text(|raw| unsafe { view.Source(raw) })?;
    let Some(live) = allowed_page(&ctx.config, &live) else {
        return Ok(());
    };
    if live != source && !navigation.is_handoff(&live, &uri) {
        return Ok(());
    }
    let suggested_path = read_text(|raw| unsafe { args.ResultFilePath(raw) })?;
    let suggested_name = Path::new(&suggested_path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| clean(n, 255))
        .unwrap_or_default();
    let automatic_certificate_asset_id =
        webview_pixabay::download(ctx.generation, &source, &uri, &suggested_name);
    let automatic = automatic_certificate_asset_id.is_some();
    if automatic
        && !ctx
            .app
            .state::<portal::Portal>()
            .automatic_certificate_enabled()
    {
        return Ok(());
    }
    let cert = automatic
        || (metadata::is_pixabay(&site, &page_url, ctx.config.mock.is_some())
            && certificate::candidate(&suggested_name));
    let limit = if cert {
        CERTIFICATE_MAX_BYTES as i64
    } else {
        MAX_BYTES
    };
    let mut total = 0;
    unsafe {
        operation.TotalBytesToReceive(&mut total)?;
    }
    if total > limit {
        if cert && !automatic {
            warn_size(&ctx.app);
        }
        return Ok(());
    }
    let auto_media = if !cert
        && crate::media::probe::classify(Path::new(&suggested_name)).0 != MediaType::Other
    {
        pixabay_auto::asset(&site, &source, &suggested_name, ctx.config.mock.is_some()).map(|id| {
            Arc::new(crate::portal::pixabay_modal::PixabayDownload::new(
                id.into(),
            ))
        })
    } else {
        None
    };
    let Ok(path) = ctx.app.state::<portal::Portal>().allocate_stage() else {
        return Ok(());
    };
    let native: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let pending = FinishedDownload {
        site,
        page_url: page_url.clone(),
        suggested_name,
        path: path.clone(),
        metadata: PageMetadata {
            automatic_certificate_asset_id,
            pixabay_download: auto_media.clone(),
            ..Default::default()
        },
        mock: ctx.config.mock.is_some(),
    };
    let id = match unsafe { args.SetResultFilePath(PCWSTR(native.as_ptr())) }
        .and_then(|()| downloads.add(&ctx.app, (ctx.generation, seq), operation, pending, cert))
    {
        Ok(id) => id,
        Err(error) => {
            portal::abandoned(&ctx.app, &path);
            return Err(error);
        }
    };
    if let Err(error) = unsafe { args.SetCancel(false) } {
        downloads.abort(&ctx.app, id);
        return Err(error);
    }
    navigation.accepted(&uri);
    if !automatic {
        downloads.capture(ctx, view, id, page_url);
    }
    if let Some(asset) = auto_media {
        webview_pixabay::begin(ctx, view, source, asset);
    }
    Ok(())
}
