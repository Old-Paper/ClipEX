// 职责：提交不可变的冲突记录、处置承诺与可重放进度。
// 输入：私有作用域、经校验的冲突 ID、目标和版本选择。
// 输出：可在取消或进程退出后继续的本机事务日志。
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{
    folders::paths::PinnedDir,
    models::SyncMediaConflictChoice,
    sync::{rclone, rclone_paths, ProviderError},
};

use super::{disk, hex_id, Conflict};

const LIMIT: u64 = 32 * 1024;

pub(super) struct Store {
    pub(super) dir: PathBuf,
    scope: String,
    _guard: PinnedDir,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Intent {
    pub(super) root_id: String,
    pub(super) path_key: String,
    pub(super) choice: Option<SyncMediaConflictChoice>,
}

impl Store {
    pub(super) fn open(private: &Path, scope: &str) -> Result<Self, ProviderError> {
        if !hex_id(scope) {
            return Err(ProviderError::InvalidPath);
        }
        let _parent = PinnedDir::existing(private).map_err(|_| ProviderError::InvalidPath)?;
        let root = rclone::private_workspace(private, "media-conflicts")?;
        let _root = PinnedDir::existing(&root).map_err(|_| ProviderError::InvalidPath)?;
        let dir = rclone::private_workspace(&root, scope)?;
        Self::existing(&dir, scope)?.ok_or(ProviderError::Integrity)
    }

    pub(super) fn existing(dir: &Path, scope: &str) -> Result<Option<Self>, ProviderError> {
        match fs::symlink_metadata(dir) {
            Ok(_) => (),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        }
        let guard = PinnedDir::existing(dir).map_err(|_| ProviderError::InvalidPath)?;
        Ok(Some(Self {
            dir: guard.path.clone(),
            scope: scope.to_owned(),
            _guard: guard,
        }))
    }

    pub(super) fn capture(&self, item: &Conflict) -> Result<(), ProviderError> {
        let id = item.id(&self.scope);
        if self.read::<Conflict>(&id, "conflict")?.is_some() {
            return Ok(());
        }
        self.write(&id, "conflict", item)
    }

    pub(super) fn conflict(&self, id: &str) -> Result<Option<Conflict>, ProviderError> {
        if self.marker(id, "done")? {
            return Ok(None);
        }
        let item = self.read::<Conflict>(id, "conflict")?;
        if item
            .as_ref()
            .is_some_and(|item| !item.valid() || item.id(&self.scope) != id)
        {
            return Err(ProviderError::Integrity);
        }
        Ok(item)
    }

    pub(super) fn intent(&self, id: &str) -> Result<Option<Intent>, ProviderError> {
        let intent = self.read::<Intent>(id, "intent")?;
        if intent.as_ref().is_some_and(|entry| {
            rclone_paths::uuid(&entry.root_id).is_err()
                || entry.path_key.is_empty()
                || entry.choice.is_none()
        }) {
            return Err(ProviderError::Integrity);
        }
        Ok(intent)
    }

    pub(super) fn commit_intent(&self, id: &str, intent: &Intent) -> Result<(), ProviderError> {
        self.write(id, "intent", intent)
    }

    pub(super) fn marker(&self, id: &str, phase: &str) -> Result<bool, ProviderError> {
        Ok(self.read::<bool>(id, phase)?.unwrap_or(false))
    }

    pub(super) fn advance(&self, id: &str, phase: &str) -> Result<(), ProviderError> {
        self.write(id, phase, &true)
    }

    pub(super) fn backup(&self, id: &str, local: bool) -> Result<disk::Target, ProviderError> {
        let ext = if local { "local-copy" } else { "remote-copy" };
        disk::target(&self.dir, &format!("{id}.{ext}"), false)
    }

    fn read<T: DeserializeOwned>(&self, id: &str, ext: &str) -> Result<Option<T>, ProviderError> {
        let Some(file) = disk::target(&self.dir, &format!("{id}.{ext}"), false)?.open(false)?
        else {
            return Ok(None);
        };
        let mut data = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            return Err(ProviderError::Integrity);
        }
        serde_json::from_slice(&data)
            .map(Some)
            .map_err(|_| ProviderError::Integrity)
    }

    fn write<T: Serialize>(&self, id: &str, ext: &str, record: &T) -> Result<(), ProviderError> {
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        let bytes = serde_json::to_vec(record).map_err(|_| ProviderError::Integrity)?;
        if bytes.len() as u64 > LIMIT {
            return Err(ProviderError::Integrity);
        }
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(self.dir.join(format!("{id}.{ext}")))
            .map_err(|error| ProviderError::from(error.error))?;
        Ok(())
    }
}
