// 职责：只在启用 sync-smoke 特性的 Windows 构建中装配离线同步验收夹具。
// 输入：经过媒体冒烟路径校验的全新临时根及安装目录内 Rclone 侧车。
// 输出：一对完全离线的交换目录和独立挂载库，不读取日常应用配置或 OAuth。
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{media::paths::is_reparse_point, models::IpcError, state::AppState};

use super::{engine::SyncEngine, rclone::RcloneStorageProvider, transfer::provider_error};

const LIBRARY_ID: &str = "00400000-0000-4000-8000-000000000001";
const PAIR_ID: &str = "00400000-0000-4000-8000-000000000002";

pub(crate) struct Fixture(PathBuf);

impl Fixture {
    pub(crate) fn checked(data: &Path, webview: &Path) -> io::Result<Self> {
        let root = data.parent().ok_or_else(invalid)?;
        if root.join("data") != data || root.join("webview") != webview {
            return Err(invalid());
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if entry.path() != webview
                || !meta.is_dir()
                || is_reparse_point(&meta)
                || fs::read_dir(entry.path())?.next().is_some()
            {
                return Err(invalid());
            }
        }
        Ok(Self(root.to_owned()))
    }

    pub(crate) fn install(self, state: &mut AppState) -> Result<(), Box<dyn std::error::Error>> {
        let engine = Arc::get_mut(&mut state.sync).ok_or("Sync fixture already shared")?;
        let library = self.0.join("library");
        let exchange = self.0.join("exchange");
        let remote = self.0.join("remote");
        for dir in [&library, &exchange, &remote, &engine.private] {
            fs::create_dir(dir)?;
        }
        let settings = {
            let mut settings = state.settings.write().unwrap();
            let sync = &mut settings.sync;
            sync.library_id = Some(LIBRARY_ID.into());
            sync.exchange_pair_id = Some(PAIR_ID.into());
            sync.exchange_dir = Some(exchange.to_str().ok_or_else(invalid)?.into());
            settings.close_to_tray = false;
            settings.network_proxy = Some(crate::models::NetworkProxyConfig {
                mode: crate::models::ProxyMode::Direct,
                ..Default::default()
            });
            settings.clone()
        };
        state.guard.reconfigure(settings);
        state.db.add_root(&library, &state.data_dir)?;
        engine.fixture_remote = Some(remote);
        engine.fixture_provider().ok_or_else(invalid)??;
        engine.set_account(Some("offline-stage-b@clipex.invalid".into()));
        Ok(())
    }
}

impl SyncEngine {
    pub(super) fn fixture_provider(&self) -> Option<Result<RcloneStorageProvider, IpcError>> {
        let remote = self.fixture_remote.as_deref()?;
        // Unlike ordinary installations, the fixture never falls back to a PATH executable.
        let provider = RcloneStorageProvider::find_executable(self.sidecar.as_deref(), "".as_ref())
            .and_then(|exe| RcloneStorageProvider::local_bisync_alias(&exe, &self.private, remote));
        Some(provider.map_err(provider_error))
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Stage B smoke requires an empty temporary root",
    )
}
