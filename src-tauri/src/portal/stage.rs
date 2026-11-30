// 职责：延迟创建本会话的临时下载区，限制同时接管的原生下载。
// 输入：WebView2 下载开始、终止与完成回调。
// 输出：只属于本会话的一次性 UUID.part 路径。
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::models::IpcError;
use tempfile::TempDir;

pub(super) struct Stage {
    base: PathBuf,
    dir: Option<TempDir>,
    active: HashSet<PathBuf>,
}

impl Stage {
    pub fn new(temp: PathBuf) -> Self {
        Self {
            base: temp.join("clipex_portal_stage"),
            dir: None,
            active: HashSet::new(),
        }
    }

    pub fn reserve(&mut self) -> Result<PathBuf, IpcError> {
        if self.active.len() >= 32 {
            return Err(IpcError::new("portal_busy", "同时下载的素材过多。"));
        }
        let path = self
            .session()?
            .join(format!("{}.part", uuid::Uuid::new_v4()));
        self.active.insert(path.clone());
        Ok(path)
    }

    pub fn quarantine(&mut self) -> Result<PathBuf, IpcError> {
        let path = self.session()?.join("quarantine");
        std::fs::create_dir_all(&path)?;
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.is_dir() || is_reparse(&meta) {
            return Err(stage_invalid());
        }
        Ok(path)
    }

    fn session(&mut self) -> Result<&Path, IpcError> {
        if self.dir.is_none() {
            let base = &self.base;
            std::fs::create_dir_all(base)?;
            let meta = std::fs::symlink_metadata(base)?;
            if !meta.is_dir() || is_reparse(&meta) {
                return Err(stage_invalid());
            }
            self.dir = Some(
                tempfile::Builder::new()
                    .prefix("session-")
                    .tempdir_in(base)?,
            );
        }
        Ok(self.dir.as_ref().expect("initialized stage").path())
    }

    pub fn release(&mut self, path: &Path) -> bool {
        self.active.remove(path)
    }

    pub fn close(&mut self) {
        self.active.clear();
        self.dir.take();
    }
}

fn stage_invalid() -> IpcError {
    IpcError::new("portal_stage_invalid", "素材网暂存目录不可用。")
}

fn is_reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
