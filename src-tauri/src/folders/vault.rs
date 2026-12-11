// 职责：约束同卷回收目录、验证回收元数据并管理有效条目。
// 输入：已固定的挂载根、回收 UUID 和普通相对路径。
// 输出：可安全还原或清理的条目及可显示的元数据。
use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::{
    mutate::io_error,
    order::OrderBranch,
    paths::{invalid, key, relative, source, split, suffix, PinnedDir, TRASH},
    write_json,
};
use crate::{
    identity::validate_uuid,
    models::{ExtraJson, IpcError, TrashEntry, TrashKind},
};

pub(crate) const META: &str = "entry.json";
pub(crate) const PAYLOAD: &str = "payload";
const MAX_META: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Metadata {
    pub version: u32,
    pub root_id: String,
    pub trash_id: String,
    pub original_rel_path: String,
    pub kind: TrashKind,
    pub trashed_at: String,
    pub(in crate::folders) assets: Vec<Association>,
    pub(in crate::folders) order: OrderBranch,
    #[serde(flatten)]
    pub extra: ExtraJson,
}

impl Default for Metadata {
    fn default() -> Self {
        Self {
            version: 0,
            root_id: String::new(),
            trash_id: String::new(),
            original_rel_path: String::new(),
            kind: TrashKind::Folder,
            trashed_at: String::new(),
            assets: Vec::new(),
            order: OrderBranch::default(),
            extra: ExtraJson::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub(super) struct Association {
    pub asset_id: String,
    pub rel_path: String,
    #[serde(flatten)]
    pub extra: ExtraJson,
}

impl Metadata {
    pub(crate) fn empty_folder(root_id: &str, trash_id: &str, rel: &str, trashed_at: &str) -> Self {
        Self {
            version: 1,
            root_id: root_id.into(),
            trash_id: trash_id.into(),
            original_rel_path: rel.into(),
            kind: TrashKind::Folder,
            trashed_at: trashed_at.into(),
            ..Self::default()
        }
    }

    pub(crate) fn is_empty_folder(&self, rel: &str, trashed_at: &str) -> bool {
        self.directory()
            && self.original_rel_path == rel
            && self.trashed_at == trashed_at
            && self.assets.is_empty()
    }

    fn validate(&self, root_id: &str, trash_id: &str) -> Result<(), IpcError> {
        validate_uuid(&self.root_id)?;
        validate_uuid(&self.trash_id)?;
        let rel = relative(&self.original_rel_path)?;
        if self.version != 1
            || self.root_id != root_id
            || self.trash_id != trash_id
            || rel.is_empty()
            || time::OffsetDateTime::parse(
                &self.trashed_at,
                &time::format_description::well_known::Rfc3339,
            )
            .is_err()
        {
            return Err(invalid());
        }
        let prefix = key(rel);
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        for asset in &self.assets {
            let asset_rel = key(relative(&asset.rel_path)?);
            validate_uuid(&asset.asset_id)?;
            let valid_location = match self.kind {
                TrashKind::Folder => {
                    suffix(&prefix, &asset_rel).is_some_and(|tail| !tail.is_empty())
                }
                TrashKind::Asset => prefix == asset_rel,
            };
            if !valid_location || !ids.insert(&asset.asset_id) || !paths.insert(asset_rel) {
                return Err(invalid());
            }
        }
        if self.kind == TrashKind::Asset && self.assets.len() != 1 {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<(), IpcError> {
        self.validate(&self.root_id, &self.trash_id)?;
        let encoded = serde_json::to_vec(self).map_err(|_| invalid())?;
        if encoded.len() as u64 > MAX_META / 2 {
            return Err(IpcError::new(
                "trash_entry_too_large",
                "目录包含过多索引记录，未移入回收站。",
            ));
        }
        write_json(dir, META, self).map_err(io_error)
    }

    pub(crate) fn view(&self) -> TrashEntry {
        TrashEntry {
            root_id: self.root_id.clone(),
            trash_id: self.trash_id.clone(),
            original_rel_path: self.original_rel_path.clone(),
            original_name: split(&self.original_rel_path).1.to_owned(),
            kind: self.kind,
            trashed_at: self.trashed_at.clone(),
            asset_count: self.assets.len() as u32,
        }
    }

    pub(crate) fn directory(&self) -> bool {
        self.kind == TrashKind::Folder
    }
}

pub(crate) fn vault(mut root: PinnedDir, create: bool) -> Result<Option<PinnedDir>, IpcError> {
    let path = root.path.join(TRASH);
    if !super::paths::present(&path)? {
        if !create {
            return Ok(None);
        }
        fs::create_dir(&path).map_err(io_error)?;
    }
    root.child(TRASH, true)?;
    Ok(Some(root))
}

pub(crate) fn open(
    vault: &PinnedDir,
    root_id: &str,
    id: &str,
) -> Result<(PinnedDir, Metadata), IpcError> {
    let (dir, data) = open_metadata(vault, root_id, id)?;
    source(&dir, PAYLOAD, data.directory(), false)?;
    Ok((dir, data))
}

pub(crate) fn open_metadata(
    vault: &PinnedDir,
    root_id: &str,
    id: &str,
) -> Result<(PinnedDir, Metadata), IpcError> {
    validate_uuid(id)?;
    let mut dir = vault.clone();
    dir.child(id, true)?;
    let path = source(&dir, META, false, true)?;
    let mut bytes = Vec::new();
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || crate::media::paths::is_reparse_point(&meta) {
            return Err(invalid());
        }
        file
    };
    #[cfg(not(windows))]
    let file = fs::File::open(&path)?;
    file.take(MAX_META + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_META {
        return Err(invalid());
    }
    let data: Metadata = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    data.validate(root_id, id)?;
    Ok((dir, data))
}

pub(crate) fn ids(vault: &PinnedDir) -> Result<Vec<String>, IpcError> {
    let mut ids = Vec::new();
    for entry in fs::read_dir(&vault.path)? {
        let entry = entry?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if validate_uuid(&id).is_ok() {
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(crate) fn remove_empty_entry(dir: PinnedDir) -> io::Result<()> {
    let path = dir.path.clone();
    if super::paths::present(&path.join(PAYLOAD))? {
        return Err(io::ErrorKind::DirectoryNotEmpty.into());
    }
    // Only dispose of the two known app-created names; never recursively delete an entry envelope.
    fs::remove_file(dir.path.join(META))?;
    drop(dir);
    fs::remove_dir(path)
}
