// 职责：读写受限的镜像根清单，区分已完成镜像与尚未完成的目录预留。
// 输入：当前库 UUID、私有暂存目录及经验证的单层镜像名。
// 输出：稳定根映射；恢复只接受已完成项，不遍历整个云端根。
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::{
    mirror_roots::{fold, validate_name, META},
    Output, RcloneStorageProvider,
};
use crate::{
    cancel::CancelToken,
    sync::{
        provider::{ProviderError, StorageProvider},
        rclone_paths::{check_cancel, remote, uuid},
    },
};

const FILE: &str = "roots_manifest.json";
const LIMIT: u64 = 256 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Manifest {
    version: u32,
    library_id: String,
    pub(super) roots: BTreeMap<String, String>,
    pending: BTreeSet<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

impl Manifest {
    pub(super) fn load(
        provider: &RcloneStorageProvider,
        library: &str,
        cancel: &CancelToken,
    ) -> Result<Self, ProviderError> {
        let parent = format!("{META}/{}", uuid(library)?);
        let path = format!("{parent}/{FILE}");
        let files = provider.mirror_listing(&parent, true, cancel)?;
        let mut file = files.iter().filter(|item| item.path == FILE);
        let Some(item) = file.next() else {
            return Ok(Self {
                version: 1,
                library_id: library.into(),
                ..Self::default()
            });
        };
        if file.next().is_some() || item.size <= 0 || item.size as u64 > LIMIT {
            return Err(ProviderError::Integrity);
        }
        let size = item.size as u64;
        let reader = provider.read_object_bounded(&path, size, cancel)?;
        let mut bytes = Vec::new();
        reader.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(ProviderError::Integrity);
        }
        let manifest: Self =
            serde_json::from_slice(&bytes).map_err(|_| ProviderError::Integrity)?;
        manifest.validate(library)?;
        Ok(manifest)
    }

    fn validate(&self, library: &str) -> Result<(), ProviderError> {
        if self.version != 1 || self.library_id != library {
            return Err(ProviderError::Integrity);
        }
        let mut names = BTreeSet::new();
        for (root, name) in &self.roots {
            uuid(root).map_err(|_| ProviderError::Integrity)?;
            validate_name(name).map_err(|_| ProviderError::Integrity)?;
            if !names.insert(fold(name)) {
                return Err(ProviderError::Integrity);
            }
        }
        if !self
            .pending
            .iter()
            .all(|root| self.roots.contains_key(root))
        {
            return Err(ProviderError::Integrity);
        }
        Ok(())
    }

    pub(super) fn reserve(&mut self, root: String) {
        self.pending.insert(root);
    }

    pub(super) fn complete(&mut self, root: &str) {
        self.pending.remove(root);
    }

    pub(super) fn ready(&self) -> impl Iterator<Item = &str> {
        self.roots
            .iter()
            .filter_map(|(id, name)| (!self.pending.contains(id)).then_some(name.as_str()))
    }

    pub(super) fn upload(
        &self,
        provider: &RcloneStorageProvider,
        private: &Path,
        cancel: &CancelToken,
    ) -> Result<(), ProviderError> {
        check_cancel(cancel)?;
        self.validate(&self.library_id)?;
        let bytes = serde_json::to_vec(self).map_err(|_| ProviderError::Integrity)?;
        if bytes.len() as u64 > LIMIT {
            return Err(ProviderError::Integrity);
        }
        let dir = tempfile::Builder::new()
            .prefix("mirror-manifest-")
            .tempdir_in(private)?;
        let mut staging = tempfile::NamedTempFile::new_in(dir.path())?;
        staging.write_all(&bytes)?;
        staging.as_file().sync_all()?;
        let path = dir.path().join(FILE);
        let file = staging
            .persist_noclobber(&path)
            .map_err(|error| error.error)?;
        drop(file);
        // A single object update: Drive publishes a completed upload; local uses rclone's temp rename.
        let target = remote(&format!("{META}/{}/{FILE}", self.library_id))?;
        provider.run(
            vec![
                "copyto".into(),
                "--checksum".into(),
                path.into_os_string(),
                target.into(),
            ],
            Output::Ignore,
            cancel,
        )?;
        Ok(())
    }
}
