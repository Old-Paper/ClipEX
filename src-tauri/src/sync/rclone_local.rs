// 职责：向 Windows 调试集成测试提供仅本地的加密 Rclone 别名。
// 输入：离线侧车可执行文件与测试临时目录。
// 输出：复用生产传输链路、不接触真实账号的适配器。
use super::*;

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
            local_remote: Some(canonical_directory(remote)?),
        })
    }
}
