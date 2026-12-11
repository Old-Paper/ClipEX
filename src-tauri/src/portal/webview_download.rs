// 职责：把原生下载转入随机 .part 文件，并限制下载大小。
// 输入：WebView2 DownloadStarting/StateChanged/BytesReceivedChanged 与当前站点。
// 输出：完成后向后台归档交接文件及只读页面快照，失败时释放暂存。
#[path = "webview_download_admission.rs"]
mod admission;
#[path = "webview_download_metadata.rs"]
mod capture;
#[path = "webview_metadata.rs"]
mod webpage;
use admission::{accept, warn_media_size, warn_size};

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use tauri::AppHandle;
use uuid::Uuid;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler, StateChangedEventHandler,
};

use super::{webview_download_navigation::DownloadNavigation, Context};
use crate::{
    models::CERTIFICATE_MAX_BYTES,
    portal::{self, transfer::FinishedDownload},
};

const MAX_BYTES: i64 = 1024 * 1024 * 1024;
struct Transfer {
    operation: ICoreWebView2DownloadOperation,
    bytes_token: i64,
    state_token: i64,
    origin: (u64, u64),
    download: FinishedDownload,
    has_metadata: bool,
    complete: bool,
    certificate: bool,
}

impl Transfer {
    fn detach(&self) {
        unsafe {
            let _ = self.operation.remove_StateChanged(self.state_token);
            let _ = self.operation.remove_BytesReceivedChanged(self.bytes_token);
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Downloads(Rc<RefCell<HashMap<Uuid, Transfer>>>);

impl Downloads {
    pub(super) fn abort_all(&self, app: &AppHandle) {
        let transfers = self.0.take();
        for (_, transfer) in transfers {
            transfer.detach();
            unsafe {
                let _ = transfer.operation.Cancel();
            }
            portal::abandoned(app, &transfer.download.path);
        }
    }

    fn abort(&self, app: &AppHandle, id: Uuid) {
        let transfer = self.0.borrow_mut().remove(&id);
        if let Some(transfer) = transfer {
            transfer.detach();
            unsafe {
                let _ = transfer.operation.Cancel();
            }
            portal::abandoned(app, &transfer.download.path);
        }
    }

    fn deliver(&self, app: &AppHandle, id: Uuid) {
        let removed = {
            let mut entries = self.0.borrow_mut();
            let ready = entries
                .get(&id)
                .is_some_and(|t| t.complete && t.has_metadata);
            if !ready {
                return;
            }
            entries.remove(&id)
        };
        if let Some(t) = removed {
            t.detach();
            portal::finished(app, t.origin, t.download);
        }
    }

    fn update(&self, app: &AppHandle, id: Uuid) -> windows::core::Result<()> {
        let transfer = self.0.borrow().get(&id).map(|t| {
            (
                t.operation.clone(),
                t.certificate,
                t.download.metadata.automatic_certificate_asset_id.is_some(),
            )
        });
        let Some((op, cert, automatic)) = transfer else {
            return Ok(());
        };
        let limit = if cert {
            CERTIFICATE_MAX_BYTES as i64
        } else {
            MAX_BYTES
        };
        let mut bytes = 0;
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
        let query_err = unsafe {
            op.BytesReceived(&mut bytes)
                .and_then(|_| op.State(&mut state))
        }
        .is_err();
        if query_err || bytes > limit || state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
            if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                let _ = unsafe { op.InterruptReason(&mut reason) };
            }
            self.abort(app, id);
            if !automatic {
                if bytes > limit {
                    if cert {
                        warn_size(app);
                    } else {
                        warn_media_size(app);
                    }
                } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED
                    && reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                {
                    let msg = if matches!(
                        reason,
                        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
                            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
                    ) {
                        "素材下载被站点拒绝，请先完成页面验证或登录站点后重试。"
                    } else if matches!(
                        reason,
                        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
                            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT
                            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
                            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
                            | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED
                    ) {
                        "素材下载中途连接中断或代理超时，请重试。"
                    } else {
                        "素材下载意外中断，请重试。"
                    };
                    portal::notify(
                        app,
                        crate::models::PortalChange {
                            notice: Some(msg.into()),
                            ..Default::default()
                        },
                    );
                }
            }
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            if let Some(t) = self.0.borrow_mut().get_mut(&id) {
                t.complete = true;
            }
            self.deliver(app, id);
        }
        Ok(())
    }

    fn add(
        &self,
        app: &AppHandle,
        origin: (u64, u64),
        operation: ICoreWebView2DownloadOperation,
        download: FinishedDownload,
        certificate: bool,
    ) -> windows::core::Result<Uuid> {
        let id = Uuid::new_v4();
        let weak = Rc::downgrade(&self.0);
        let handle = app.clone();
        let progress = BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
            weak.upgrade()
                .map(|pool| Downloads(pool).update(&handle, id))
                .unwrap_or(Ok(()))
        }));
        let weak = Rc::downgrade(&self.0);
        let handle = app.clone();
        let changed = StateChangedEventHandler::create(Box::new(move |_, _| {
            weak.upgrade()
                .map(|pool| Downloads(pool).update(&handle, id))
                .unwrap_or(Ok(()))
        }));
        let mut bytes_token = 0;
        let mut state_token = 0;
        unsafe {
            operation.add_BytesReceivedChanged(&progress, &mut bytes_token)?;
            if let Err(error) = operation.add_StateChanged(&changed, &mut state_token) {
                let _ = operation.remove_BytesReceivedChanged(bytes_token);
                return Err(error);
            }
        }
        self.0.borrow_mut().insert(
            id,
            Transfer {
                operation,
                bytes_token,
                state_token,
                certificate,
                has_metadata: download.metadata.automatic_certificate_asset_id.is_some(),
                complete: false,
                origin,
                download,
            },
        );
        Ok(id)
    }
}

pub(super) fn install(
    view: &ICoreWebView2,
    ctx: Context,
    downloads: Downloads,
    navigation: DownloadNavigation,
    hooks: &mut super::child_security::Hooks,
) -> Result<(), crate::models::PortalDiagnostic> {
    use super::child_security::event;
    use portal::diagnostics::{hresult, warning};
    use windows::core::Interface;
    let view: ICoreWebView2_4 = view.cast().map_err(|e| hresult("download_interface", e))?;
    let handler = DownloadStartingEventHandler::create(Box::new(move |sender, args| {
        if let (Some(sender), Some(args)) = (sender, args) {
            if let Err(error) = accept(&ctx, &downloads, &navigation, &sender, &args) {
                portal::diagnostics::warning(&portal::diagnostics::hresult(
                    "download_start",
                    error,
                ));
            }
        }
        Ok(())
    }));
    unsafe {
        event!(
            hooks,
            view,
            add_DownloadStarting,
            remove_DownloadStarting,
            handler
        );
    }
    Ok(())
}
