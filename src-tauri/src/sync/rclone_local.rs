// 职责：向 Windows 调试集成测试提供仅本地的加密 Rclone 别名。
// 输入：离线侧车可执行文件与测试临时目录。
// 输出：复用生产传输链路、不接触真实账号的适配器。
use super::*;

pub(super) enum Remote {
    Alias(PathBuf),
    #[cfg(any(test, feature = "sync-smoke"))]
    Bisync(PathBuf),
}

impl Remote {
    pub(super) fn config(&self, dir: &Path) -> Result<session::Config, ProviderError> {
        match self {
            Self::Alias(path) => session::Config::local_alias(dir, path),
            #[cfg(any(test, feature = "sync-smoke"))]
            Self::Bisync(path) => session::Config::local_bisync_alias(dir, path),
        }
    }
}

impl RcloneStorageProvider {
    #[doc(hidden)]
    pub fn local_alias(
        exe: &Path,
        private_dir: &Path,
        remote: &Path,
    ) -> Result<Self, ProviderError> {
        let private_dir = canonical_directory(private_dir)?;
        Ok(Self {
            exe: fs::canonicalize(exe)?,
            private: private::workspace(&private_dir, "rclone")?,
            vault: Arc::new(TokenVault::new(&private_dir)),
            lock: Arc::default(),
            active: Mutex::default(),
            proxy: ResolvedProxy::default(),
            folder: String::new(),
            reporter: None,
            local_remote: Some(Remote::Alias(canonical_directory(remote)?)),
        })
    }

    #[cfg(any(test, feature = "sync-smoke"))]
    pub(in crate::sync) fn local_bisync_alias(
        exe: &Path,
        private_dir: &Path,
        remote: &Path,
    ) -> Result<Self, ProviderError> {
        let mut provider = Self::local_alias(exe, private_dir, remote)?;
        let meta = private::workspace(&canonical_directory(remote)?, mirror_roots::META)?;
        provider.local_remote = Some(Remote::Bisync(meta));
        Ok(provider)
    }
}
