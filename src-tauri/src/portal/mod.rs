// 职责：连接原生素材网、下载暂存、归档工作线程及主窗口事件。
// 输入：启动配置、已接管的下载、原生窗口事件与类型化 IPC。
// 输出：会话队列和仅发送至 main 的脱敏通知。
pub mod certificate;
mod config;
#[cfg(windows)]
mod diagnostics;
pub mod filing;
#[cfg(windows)]
pub(crate) mod lifecycle;
pub mod metadata;
pub(crate) mod phase4_fixture;
mod pixabay_auto;
pub mod pixabay_modal;
pub mod pixabay_tags;
mod runtime;
pub mod sites;
pub(crate) mod sniffer;
mod stage;
#[cfg(windows)]
mod tab_registry;
pub mod transfer;
mod url_policy;
#[cfg(windows)]
mod viewport_layout;
#[cfg(windows)]
mod webview_proxy;
#[cfg(windows)]
mod webview_win;

use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use tauri::{AppHandle, Emitter, EventTarget, Manager};

use crate::{
    cancel::CancelToken,
    models::{IpcError, NetworkProxyConfig, PortalChange, PortalMode, PortalTargets},
};

use config::PortalConfig;
use filing::FilingService;
use stage::Stage;

#[derive(Clone)]
struct Preferences {
    mode: PortalMode,
    targets: PortalTargets,
    include_web_tags: bool,
    include_certificate: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mode: PortalMode::default(),
            targets: PortalTargets::default(),
            include_web_tags: true,
            include_certificate: true,
        }
    }
}

pub(crate) struct Portal {
    pub config: Arc<PortalConfig>,
    stage: Mutex<Stage>,
    sniffer: Mutex<sniffer::Sniffer>,
    filing: Mutex<FilingService>,
    preferences: Mutex<Preferences>,
    monitoring: AtomicBool,
    window_cancel: Mutex<CancelToken>,
}

impl Portal {
    pub fn new(
        data_dir: PathBuf,
        isolated: bool,
        public_witness: Option<&crate::bootstrap::public_witness::Witness>,
        proxy: impl Fn() -> NetworkProxyConfig + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let config = PortalConfig::new(data_dir.clone(), isolated, proxy)?;
        let temp = if let Some(w) = public_witness {
            w.stage.clone()
        } else if config.mock.is_some() || config.phase4_fixture.is_some() {
            data_dir
                .parent()
                .expect("isolated smoke root")
                .join("stage-temp")
        } else {
            std::env::temp_dir()
        };
        Ok(Self {
            config,
            stage: Mutex::new(Stage::new(temp)),
            sniffer: Mutex::default(),
            filing: Mutex::default(),
            preferences: Mutex::default(),
            monitoring: AtomicBool::new(false),
            window_cancel: Mutex::new(CancelToken::new()),
        })
    }

    #[cfg(windows)]
    pub fn allocate_stage(&self) -> Result<PathBuf, IpcError> {
        self.stage.lock().unwrap().reserve()
    }

    #[cfg(windows)]
    pub fn download_quarantine(&self) -> Result<PathBuf, IpcError> {
        self.stage.lock().unwrap().quarantine()
    }

    pub fn window_cancel(&self) -> CancelToken {
        self.window_cancel.lock().unwrap().clone()
    }

    fn cancel_window_jobs(&self) {
        let mut cancel = self.window_cancel.lock().unwrap();
        cancel.cancel();
        *cancel = CancelToken::new();
    }

    fn preferences(&self) -> Preferences {
        self.preferences.lock().unwrap().clone()
    }

    #[cfg(windows)]
    pub(super) fn automatic_certificate_enabled(&self) -> bool {
        self.preferences.lock().unwrap().include_certificate
    }

    pub fn settings(
        &self,
        mode: PortalMode,
        targets: PortalTargets,
        include_web_tags: bool,
        include_certificate: bool,
    ) {
        *self.preferences.lock().unwrap() = Preferences {
            mode,
            targets,
            include_web_tags,
            include_certificate,
        };
    }
}

#[cfg(windows)]
pub(crate) use runtime::finished;
pub(crate) use runtime::{archive, archive_all, discard, monitor, on_ui, view, worker};

pub(crate) fn close(app: &AppHandle) {
    let Some(portal) = app.try_state::<Portal>() else {
        return;
    };
    #[cfg(windows)]
    let _ = lifecycle::sleep(app);
    #[cfg(not(windows))]
    portal.cancel_window_jobs();
    portal.filing.lock().unwrap().clear();
    portal.stage.lock().unwrap().close();
}

#[cfg(windows)]
pub(crate) fn abandoned(app: &AppHandle, path: &Path) {
    let portal = app.state::<Portal>();
    if portal.stage.lock().unwrap().release(path) {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn notify(app: &AppHandle, change: PortalChange) {
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "portal-changed",
        change,
    );
}
