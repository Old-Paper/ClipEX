// 职责：适配 Rclone 的列出、流式读取、上传与专用媒体交换。
// 输入：Sidecar 和 PATH 位置、账号 Vault、安全的对象键及取消令牌。
// 输出：结构化错误、受限远端操作与用后销毁的私有配置。
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, TryLockError},
    thread,
};

use super::{
    provider::ProviderError,
    proxy::ResolvedProxy,
    rclone_paths::{canonical_directory, check_cancel, inspect_exchange},
    vault::TokenVault,
};
use crate::{cancel::CancelToken, media::paths::is_reparse_point};

#[path = "rclone_bisync.rs"]
pub(super) mod bisync;
#[path = "rclone_command.rs"]
mod command;
#[path = "conflict_remote.rs"]
pub(super) mod conflict_remote;
#[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
#[path = "rclone_local.rs"]
mod local;
#[path = "rclone_mirror.rs"]
mod mirror;
#[path = "mirror_manifest.rs"]
mod mirror_manifest;
#[path = "mirror_roots.rs"]
pub(crate) mod mirror_roots;
#[cfg(all(test, windows))]
#[path = "../../tests/support/stage3_rclone_media.rs"]
mod mirror_tests;
#[path = "rclone_objects.rs"]
mod objects;
#[path = "rclone_private.rs"]
mod private;
#[path = "rclone_session.rs"]
mod session;
use super::engine::progress::{Reporter, Update};
use command::Output;
pub(super) use command::OBSERVED_PREFIX;

pub(super) fn private_workspace(parent: &Path, name: &str) -> io::Result<PathBuf> {
    private::workspace(parent, name)
}

pub(super) fn clear_sessions(sync_dir: &Path) -> Result<(), ProviderError> {
    let path = sync_dir.join("rclone");
    match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
        Ok(meta) if !meta.is_dir() || is_reparse_point(&meta) => {
            return Err(ProviderError::InvalidPath)
        }
        Ok(_) => (),
    }
    let path = canonical_directory(&path)?;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().unwrap_or_default();
        if name.starts_with("run-") || name == "rclone.conf" {
            let metadata = fs::symlink_metadata(entry.path())?;
            if is_reparse_point(&metadata) {
                return Err(ProviderError::InvalidPath);
            }
            if metadata.is_dir() && name.starts_with("run-") {
                inspect_exchange(&entry.path(), &CancelToken::new(), false)?;
                fs::remove_dir_all(entry.path())?;
            } else if metadata.is_file() && name == "rclone.conf" {
                fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

pub struct RcloneStorageProvider {
    exe: PathBuf,
    private: PathBuf,
    vault: Arc<TokenVault>,
    lock: Arc<Mutex<()>>,
    active: Mutex<CancelToken>,
    proxy: ResolvedProxy,
    folder: String,
    reporter: Option<Reporter>,
    #[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
    local_remote: Option<local::Remote>,
}

impl RcloneStorageProvider {
    pub fn find_executable(sidecar: Option<&Path>, path: &OsStr) -> Result<PathBuf, ProviderError> {
        sidecar
            .into_iter()
            .map(Path::to_path_buf)
            .chain(std::env::split_paths(path))
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| {
                let dir = canonical_directory(&dir).ok()?;
                let file = dir.join("rclone.exe");
                let meta = fs::symlink_metadata(&file).ok()?;
                (meta.is_file() && !is_reparse_point(&meta)).then_some(file)
            })
            .ok_or(ProviderError::RcloneMissing)
    }

    pub fn available(sidecar: Option<&Path>) -> bool {
        Self::find_executable(sidecar, &std::env::var_os("PATH").unwrap_or_default()).is_ok()
    }

    pub fn discover(
        sidecar: Option<&Path>,
        private_dir: &Path,
        vault: Arc<TokenVault>,
        account_lock: Arc<Mutex<()>>,
        proxy: ResolvedProxy,
        folder_id: &str,
    ) -> Result<Self, ProviderError> {
        let exe = Self::find_executable(sidecar, &std::env::var_os("PATH").unwrap_or_default())?;
        if folder_id.is_empty()
            || folder_id.len() > 256
            || !folder_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(ProviderError::NotConfigured);
        }
        let private = private::workspace(&canonical_directory(private_dir)?, "rclone")?;
        Ok(Self {
            exe,
            private,
            vault,
            lock: account_lock,
            active: Mutex::default(),
            proxy,
            folder: folder_id.into(),
            reporter: None,
            #[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
            local_remote: None,
        })
    }

    pub(super) fn with_reporter(mut self, reporter: Reporter) -> Self {
        self.reporter = Some(reporter);
        self
    }

    fn reported_output(&self) -> Output {
        self.reporter
            .clone()
            .map_or(Output::Ignore, Output::Progress)
    }

    fn root_progress(&self, index: usize, total: usize) {
        if let Some(report) = &self.reporter {
            report(Update::Root {
                index: u32::try_from(index + 1).unwrap_or(u32::MAX),
                total: u32::try_from(total).unwrap_or(u32::MAX),
            });
        }
    }

    fn run(
        &self,
        args: Vec<OsString>,
        output: Output,
        cancel: &CancelToken,
    ) -> Result<Output, ProviderError> {
        let operation = self
            .active
            .lock()
            .map_err(|_| ProviderError::Configuration)?
            .clone();
        let _lease = loop {
            check_cancel(cancel)?;
            check_cancel(&operation)?;
            match self.lock.try_lock() {
                Ok(lease) => break lease,
                Err(TryLockError::WouldBlock) => thread::sleep(command::POLL),
                Err(TryLockError::Poisoned(_)) => return Err(ProviderError::Configuration),
            }
        };
        let dir = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(&self.private)?;
        #[cfg(all(windows, any(test, debug_assertions, feature = "sync-smoke")))]
        let config = match &self.local_remote {
            Some(remote) => remote.config(dir.path())?,
            None => session::Config::write(dir.path(), &self.vault, &self.folder)?,
        };
        #[cfg(not(all(windows, any(test, debug_assertions, feature = "sync-smoke"))))]
        let config = session::Config::write(dir.path(), &self.vault, &self.folder)?;
        let result = command::run(
            &self.exe,
            args,
            &config,
            &self.proxy,
            output,
            cancel,
            &operation,
        );
        let result = match result {
            Ok(output) => config.save_refresh(&self.vault).map(|_| output),
            Err(err) => Err(err),
        };
        // TempDir drops in all early-return paths. Explicitly check cleanup on ordinary exits.
        dir.close().map_err(|_| ProviderError::Configuration)?;
        result
    }
}
