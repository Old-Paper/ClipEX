// 职责：将仅含可忽略伴生文件的目录可逆地移入 ClipEX 回收站。
// 输入：已固定库根、目录相对路径和有限的直接子项身份快照。
// 输出：普通回收条目、阻塞子项以及无覆盖的撤销与补偿。
use std::{fs, path::Path, time::SystemTime};

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{conflict, disk, valid, Operation};
use crate::{
    folders::{
        paths::{name, present, timestamp, PinnedDir},
        rename,
        vault::{self, Metadata, PAYLOAD},
    },
    identity::validate_uuid,
    mcp::{
        tool_error::ToolError,
        tools_files::{open_identity, Identity},
    },
    media::{ignore_rules::is_sidecar_name, paths::path_key},
    models::IpcError,
};

const MAX_ENTRIES: usize = 200;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Archive {
    pub(super) rel: String,
    pub(super) trash_id: String,
    trashed_at: String,
    entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Entry {
    leaf: String,
    identity: Identity,
}

pub(super) fn plan(
    tx: &Transaction<'_>,
    root_id: &str,
    dir: &PinnedDir,
    ignore_sidecars: bool,
) -> Result<(Operation, Value), ToolError> {
    let Some(archive) = inspect(tx, root_id, dir, ignore_sidecars)? else {
        return Ok((
            Operation::RemoveEmpty(dir.rel.clone()),
            json!({"op":"remove_empty","relative_path":dir.rel}),
        ));
    };
    let leaves = archive
        .entries
        .iter()
        .map(|entry| &entry.leaf)
        .collect::<Vec<_>>();
    let preview = json!({"op":"remove_empty","relative_path":dir.rel,
        "archived_sidecars":leaves,"trash_id":archive.trash_id});
    Ok((Operation::ArchiveSidecars(archive), preview))
}

fn inspect(
    tx: &Transaction<'_>,
    root_id: &str,
    dir: &PinnedDir,
    ignore_sidecars: bool,
) -> Result<Option<Archive>, ToolError> {
    let mut entries = Vec::new();
    let mut blocking = Vec::new();
    let mut truncated = false;
    for child in fs::read_dir(&dir.path)? {
        let child = child?;
        let raw = child.file_name();
        if ignore_sidecars && entries.len() < MAX_ENTRIES {
            if let Some(leaf) = raw.to_str().filter(|leaf| is_sidecar_name(leaf)) {
                if let Ok(entry) = identity(&child.path(), leaf) {
                    let key = path_key(&child.path())?;
                    if !is_indexed(tx, &key)? {
                        entries.push(entry);
                        continue;
                    }
                }
            }
        }
        if blocking.len() < MAX_ENTRIES {
            blocking.push(raw.to_string_lossy().into_owned());
        } else {
            truncated = true;
            break;
        }
    }
    if !blocking.is_empty() {
        return Err(blocking_error(blocking, truncated));
    }
    if entries.is_empty() {
        return Ok(None);
    }
    if disk::has_live_rows(tx, root_id, &dir.path)? {
        return Err(conflict().into());
    }
    entries.sort_by(|a, b| a.leaf.cmp(&b.leaf));
    Ok(Some(Archive {
        rel: dir.rel.clone(),
        trash_id: Uuid::new_v4().to_string(),
        trashed_at: timestamp(SystemTime::now()).ok_or_else(conflict)?,
        entries,
    }))
}

fn blocking_error(mut entries: Vec<String>, truncated: bool) -> ToolError {
    entries.sort();
    ToolError::with_details(
        IpcError::new("mcp_folder_not_empty", "目录仍有阻塞子项，无法移除。"),
        json!({"blocking_entries":entries,"blocking_entries_truncated":truncated}),
    )
}

fn identity(path: &Path, leaf: &str) -> Result<Entry, IpcError> {
    name(leaf)?;
    let (_, identity) = open_identity(path, false, leaf)?;
    Ok(Entry {
        leaf: leaf.into(),
        identity,
    })
}

fn is_indexed(tx: &Transaction<'_>, key: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM locations WHERE path_key=?1)",
        [key],
        |row| row.get(0),
    )
}

impl Archive {
    fn validate(&self) -> Result<(), IpcError> {
        valid(&self.rel)?;
        validate_uuid(&self.trash_id)?;
        if self.entries.is_empty()
            || self.entries.len() > MAX_ENTRIES
            || self
                .entries
                .windows(2)
                .any(|pair| pair[0].leaf >= pair[1].leaf)
            || self
                .entries
                .iter()
                .any(|entry| !is_sidecar_name(&entry.leaf) || name(&entry.leaf).is_err())
        {
            return Err(conflict());
        }
        Ok(())
    }

    fn matches_contents(&self, path: &Path) -> Result<bool, IpcError> {
        let mut count = 0;
        for child in fs::read_dir(path)? {
            let child = child?;
            let raw = child.file_name();
            let Some(leaf) = raw.to_str() else {
                return Ok(false);
            };
            let Ok(index) = self
                .entries
                .binary_search_by_key(&leaf, |entry| entry.leaf.as_str())
            else {
                return Ok(false);
            };
            if !identity(&child.path(), leaf).is_ok_and(|entry| entry == self.entries[index]) {
                return Ok(false);
            }
            count += 1;
        }
        Ok(count == self.entries.len())
    }

    fn entry(&self, vault: &PinnedDir, root_id: &str) -> Result<PinnedDir, IpcError> {
        let (dir, metadata) = vault::open_metadata(vault, root_id, &self.trash_id)?;
        if !metadata.is_empty_folder(&self.rel, &self.trashed_at) {
            return Err(conflict());
        }
        Ok(dir)
    }

    pub(super) fn is_at(
        &self,
        tx: &Transaction<'_>,
        root: &PinnedDir,
        root_id: &str,
        after: bool,
    ) -> Result<bool, IpcError> {
        self.validate()?;
        let (_parent, source) = disk::parent(root, &self.rel)?;
        if disk::has_live_rows(tx, root_id, &source)? {
            return Ok(false);
        }
        for entry in &self.entries {
            if is_indexed(tx, &path_key(&source.join(&entry.leaf))?)? {
                return Ok(false);
            }
        }
        let vault = vault::vault(root.clone(), false)?;
        if after {
            let Some(vault) = vault else { return Ok(false) };
            if present(&source)? {
                return Ok(false);
            }
            let Ok(mut entry) = self.entry(&vault, root_id) else {
                return Ok(false);
            };
            if entry.child(PAYLOAD, false).is_err() {
                return Ok(false);
            }
            return Ok(!disk::has_live_rows(tx, root_id, &entry.path)?
                && self.matches_contents(&entry.path)?);
        }
        let mut dir = root.clone();
        if dir.descend(&self.rel).is_err()
            || dir.rel != self.rel
            || !self.matches_contents(&dir.path)?
        {
            return Ok(false);
        }
        let Some(mut vault) = vault else {
            return Ok(true);
        };
        if !present(&vault.path.join(&self.trash_id))? {
            return Ok(true);
        }
        vault.child(&self.trash_id, true)?;
        Ok(!present(&vault.path.join(PAYLOAD))?)
    }

    pub(super) fn apply(
        &self,
        root: &PinnedDir,
        root_id: &str,
        reverse: bool,
    ) -> Result<Option<PinnedDir>, IpcError> {
        self.validate()?;
        let (_parent, source) = disk::parent(root, &self.rel)?;
        let mut vault = vault::vault(root.clone(), !reverse)?.ok_or_else(conflict)?;
        if reverse {
            let dir = self.entry(&vault, root_id)?;
            self.transfer(&dir.path.join(PAYLOAD), &source)?;
            return Ok(Some(dir));
        }
        let entry = vault.path.join(&self.trash_id);
        fs::create_dir(&entry)?;
        if let Err(error) = vault.child(&self.trash_id, true) {
            let _ = fs::remove_dir(&entry);
            return Err(error);
        }
        let metadata = Metadata::empty_folder(root_id, &self.trash_id, &self.rel, &self.trashed_at);
        if let Err(error) = metadata.save(&vault.path) {
            drop(vault);
            let _ = fs::remove_dir(&entry);
            return Err(error);
        }
        if let Err(error) = self.transfer(&source, &vault.path.join(PAYLOAD)) {
            if error.code != "file_rollback_failed" {
                let _ = vault::remove_empty_entry(vault);
            }
            return Err(error);
        }
        Ok(None)
    }

    pub(super) fn rearchive(&self, root: &PinnedDir, root_id: &str) -> Result<(), IpcError> {
        let (_parent, source) = disk::parent(root, &self.rel)?;
        let vault = vault::vault(root.clone(), false)?.ok_or_else(conflict)?;
        let dir = self.entry(&vault, root_id)?;
        self.transfer(&source, &dir.path.join(PAYLOAD))
    }

    fn transfer(&self, from: &Path, to: &Path) -> Result<(), IpcError> {
        #[cfg(windows)]
        let handle = rename::open_rename(from, true).map_err(|_| conflict())?;
        #[cfg(windows)]
        let rename = |_: &Path, to: &Path| rename::rename_handle(&handle, to);
        #[cfg(not(windows))]
        let rename = |from: &Path, to: &Path| rename::rename(from, to, true);
        if present(to)? || !self.matches_contents(from)? {
            return Err(conflict());
        }
        rename(from, to).map_err(|_| conflict())?;
        // A new entry can arrive between enumeration and rename. Return the whole directory intact.
        if !self.matches_contents(to).unwrap_or(false) {
            rename(to, from).map_err(|_| disk::rollback_error())?;
            return Err(conflict());
        }
        Ok(())
    }
}
