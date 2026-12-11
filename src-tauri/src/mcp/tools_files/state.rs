// 职责：定义并读写文件整理的可逆 SQLite 位置与元数据快照。
// 输入：在线挂载、素材位置、原件标识和明确请求的整理字段。
// 输出：仅修改 locations、assets 的星级时钟和 notes，保留素材身份。
use std::path::Path;

use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::{
    db::{next_note_version, notes::unix_ms, sync_meta::NOTE_LWW_CLOCK_PATH, MediaRoot},
    media::paths::path_key,
    models::IpcError,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(in crate::mcp) struct FileChange {
    pub(in crate::mcp) items: Vec<Item>,
    // Older journals cannot prove who created the directories.
    #[serde(default)]
    pub(super) created_dirs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(in crate::mcp) struct Item {
    pub id: String,
    pub root: String,
    pub(super) before: Snapshot,
    pub(super) after: Snapshot,
    pub(super) file: super::disk::Identity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) sidecars: Vec<super::sidecars::Sidecar>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub rel: String,
    pub key: String,
    pub stars: Stars,
    pub note: Option<Note>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Stars {
    pub value: u8,
    pub time: i64,
    pub device: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Note {
    pub body: String,
    pub time: i64,
    pub device: String,
    pub extra: String,
}

impl FileChange {
    pub(in crate::mcp) fn prepare_undo_notes(
        &mut self,
        tx: &Transaction<'_>,
        device: &str,
    ) -> Result<(), IpcError> {
        let now = unix_ms();
        for item in &mut self.items {
            if item.before.note != item.after.note {
                let base = item.after.note.as_ref().ok_or_else(|| conflict(&item.id))?;
                let original = item.before.note.take();
                let extra = note_extra(tx, original.as_ref())?;
                // Only the staged undo changes: recovery must see the exact committed version.
                item.before.note = Some(Note {
                    body: original.map_or_else(String::new, |note| note.body),
                    time: next_note_version(now, Some(base.time))?,
                    device: device.into(),
                    extra,
                });
            }
        }
        Ok(())
    }
}

pub(super) fn note_extra(tx: &Transaction<'_>, note: Option<&Note>) -> Result<String, IpcError> {
    let Some(note) = note else {
        return Ok("{}".into());
    };
    Ok(tx.query_row(
        "SELECT CASE WHEN json_type(?1,?2) IS NULL THEN ?1 ELSE json_remove(?1,?2) END",
        params![note.extra, NOTE_LWW_CLOCK_PATH],
        |r| r.get(0),
    )?)
}

impl Item {
    pub(super) fn expected(&self, after: bool) -> &Snapshot {
        if after {
            &self.after
        } else {
            &self.before
        }
    }
}

pub(super) fn root(
    tx: &Transaction<'_>,
    id: &str,
    online: &[String],
) -> Result<MediaRoot, IpcError> {
    if !online.iter().any(|r| r == id) {
        return Err(conflict(id));
    }
    tx.query_row(
        "SELECT root_id,display_path,path_key FROM roots WHERE root_id=?1",
        [id],
        |r| {
            Ok(MediaRoot {
                root_id: r.get(0)?,
                display_path: r.get(1)?,
                path_key: r.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| conflict(id))
}

pub(super) fn read(tx: &Transaction<'_>, id: &str) -> Result<(String, Snapshot), IpcError> {
    let mut stmt = tx.prepare_cached(
        "SELECT l.root_id,l.rel_path,l.path_key,a.rating,a.updated_at,a.device_id
        FROM locations l JOIN assets a USING(asset_id) WHERE l.asset_id=?1 AND l.missing=0 LIMIT 2",
    )?;
    let mut rows = stmt.query([id])?;
    let r = rows.next()?.ok_or_else(|| conflict(id))?;
    let root = r.get(0)?;
    let rel = r.get(1)?;
    let key = r.get(2)?;
    let stars = Stars {
        value: r.get(3)?,
        time: r.get(4)?,
        device: r.get(5)?,
    };
    if rows.next()?.is_some() {
        return Err(conflict(id));
    }
    let note = tx
        .query_row(
            "SELECT body,updated_at,device_id,extra_json FROM notes WHERE asset_id=?1",
            [id],
            |r| {
                Ok(Note {
                    body: r.get(0)?,
                    time: r.get(1)?,
                    device: r.get(2)?,
                    extra: r.get(3)?,
                })
            },
        )
        .optional()?;
    Ok((
        root,
        Snapshot {
            rel,
            key,
            stars,
            note,
        },
    ))
}

pub(super) fn insert_location_key(
    next: &mut Snapshot,
    dir: &Path,
    leaf: &str,
) -> Result<(), IpcError> {
    next.key = path_key(&dir.join(leaf))?;
    Ok(())
}

pub(super) fn target_indexed(tx: &Transaction<'_>, key: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM locations WHERE path_key=?1)",
        [key],
        |r| r.get(0),
    )
}

pub(super) fn target_free(tx: &Transaction<'_>, key: &str, id: &str) -> Result<(), IpcError> {
    if target_indexed(tx, key)? {
        return Err(conflict(id));
    }
    Ok(())
}

pub(super) fn write(tx: &Transaction<'_>, item: &Item, reverse: bool) -> Result<(), IpcError> {
    let from = item.expected(reverse);
    let to = item.expected(!reverse);
    if from.rel != to.rel {
        let name = super::disk::split(&to.rel).1;
        if tx.execute("UPDATE locations SET rel_path=?1,path_key=?2,file_name=?3 WHERE asset_id=?4 AND root_id=?5
            AND path_key=?6 AND missing=0", params![to.rel,to.key,name,item.id,item.root,from.key])? != 1 {
            return Err(conflict(&item.id));
        }
    }
    if from.stars != to.stars {
        tx.execute(
            "UPDATE assets SET rating=?1,updated_at=?2,device_id=?3 WHERE asset_id=?4",
            params![to.stars.value, to.stars.time, to.stars.device, item.id],
        )?;
    }
    if from.note != to.note {
        let n = to.note.as_ref().ok_or_else(|| conflict(&item.id))?;
        tx.execute("INSERT INTO notes(asset_id,body,updated_at,device_id,extra_json) VALUES(?1,?2,?3,?4,?5)
            ON CONFLICT(asset_id) DO UPDATE SET body=excluded.body,updated_at=excluded.updated_at,
            device_id=excluded.device_id,extra_json=excluded.extra_json", params![item.id,n.body,n.time,n.device,n.extra])?;
    }
    Ok(())
}

pub(super) fn conflict(id: &str) -> IpcError {
    IpcError::new(
        "file_conflict",
        format!("素材或目标位置已变化、离线或被占用：{id}"),
    )
}
