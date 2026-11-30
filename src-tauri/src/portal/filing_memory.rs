// 职责：保存经过显式选择的本机归档目录，不保存默认回退路径。
// 输入：挂载 UUID、强类型归档类别和经固定句柄确认的相对目录。
// 输出：可重新验证的目录记忆及原子替换的私有 JSON。
use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    folders::{self, paths::PinnedDir},
    identity::validate_uuid,
    models::{ExtraJson, IpcError, PortalContentKind, PortalDirectoryMemory},
    state::AppState,
};

const FILE: &str = "portal_directory_memory.json";
const VERSION: u32 = 1;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct DirectoryMemory {
    version: u32,
    roots: BTreeMap<String, BTreeMap<PortalContentKind, String>>,
    #[serde(flatten)]
    extra: ExtraJson,
}

impl DirectoryMemory {
    pub(super) fn load(data: &Path) -> Result<Self, IpcError> {
        match fs::File::open(data.join(FILE)) {
            Ok(file) => {
                let saved: Self =
                    serde_json::from_reader(io::BufReader::new(file)).map_err(|_| read_error())?;
                if saved.version != VERSION
                    || saved.roots.keys().any(|id| validate_uuid(id).is_err())
                {
                    return Err(read_error());
                }
                Ok(saved)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self {
                version: VERSION,
                ..Self::default()
            }),
            Err(_) => Err(read_error()),
        }
    }

    pub(super) fn valid(
        &self,
        root_id: &str,
        kind: PortalContentKind,
        root: &PinnedDir,
    ) -> Option<&str> {
        let rel = self.roots.get(root_id)?.get(&kind)?;
        if root.clone().descend(rel).is_err() {
            return None;
        }
        Some(rel)
    }

    pub(super) fn remember(&mut self, root_id: String, kind: PortalContentKind, rel: String) {
        self.roots.entry(root_id).or_default().insert(kind, rel);
    }

    fn clear(&mut self, root_id: &str, kind: PortalContentKind) -> bool {
        let Some(kinds) = self.roots.get_mut(root_id) else {
            return false;
        };
        let changed = kinds.remove(&kind).is_some();
        if kinds.is_empty() {
            self.roots.remove(root_id);
        }
        changed
    }

    pub(super) fn save(&self, data: &Path) -> Result<(), IpcError> {
        folders::write_json(data, FILE, self).map_err(|_| {
            IpcError::new(
                "portal_memory_write",
                "无法保存归档目录记忆；原记忆未更改。",
            )
        })
    }
}

pub fn directory_memory(
    s: &AppState,
    root_id: &str,
) -> Result<Vec<PortalDirectoryMemory>, IpcError> {
    let Some(root) = s.db.get_root(root_id)? else {
        return Ok(Vec::new());
    };
    let Ok(root) = PinnedDir::root(&root, &s.data_dir) else {
        return Ok(Vec::new());
    };
    let saved = DirectoryMemory::load(&s.data_dir)?;
    let Some(kinds) = saved.roots.get(root_id) else {
        return Ok(Vec::new());
    };
    Ok(kinds
        .keys()
        .filter_map(|kind| {
            Some(PortalDirectoryMemory {
                kind: *kind,
                rel_dir: saved.valid(root_id, *kind, &root)?.to_owned(),
            })
        })
        .collect())
}

pub fn clear_directory_memory(
    s: &AppState,
    root_id: &str,
    kind: PortalContentKind,
) -> Result<(), IpcError> {
    validate_uuid(root_id)?;
    folders::serialized(s, || {
        let mut saved = DirectoryMemory::load(&s.data_dir)?;
        if saved.clear(root_id, kind) {
            saved.save(&s.data_dir)?;
        }
        Ok(())
    })
}

pub fn set_default_directory(s: &AppState, root_id: &str, rel_dir: &str) -> Result<(), IpcError> {
    use PortalContentKind::{Image, Music, Other, Sfx, Video};
    validate_uuid(root_id)?;
    folders::serialized(s, || {
        let root =
            s.db.get_root(root_id)?
                .ok_or_else(|| IpcError::new("root_missing", "素材库不存在。"))?;
        let mut target = PinnedDir::root(&root, &s.data_dir)?;
        target.descend(rel_dir)?;
        let mut saved = DirectoryMemory::load(&s.data_dir)?;
        for kind in [Image, Music, Other, Sfx, Video] {
            saved.remember(root_id.to_owned(), kind, rel_dir.to_owned());
        }
        saved.save(&s.data_dir)
    })
}

fn read_error() -> IpcError {
    IpcError::new("portal_memory_read", "无法读取本机归档目录记忆。")
}
