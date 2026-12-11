// 职责：在版权单写者事务中有条件地填充或撤销四个基础字段。
// 输入：经验证的素材标识、稀疏原值/新值快照和本机设备标识。
// 输出：保持版权同步时钟的更新；不写入证书或其他版权字段。
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use super::next_local_clock;
use crate::{identity::validate_uuid, models::IpcError};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Field {
    SourcePlatform,
    Author,
    SourceUrl,
    RightsStatus,
}

impl Field {
    fn column(self) -> &'static str {
        match self {
            Self::SourcePlatform => "source_platform",
            Self::Author => "author_name",
            Self::SourceUrl => "source_url",
            Self::RightsStatus => "license_status",
        }
    }

    pub(crate) fn empty(self, value: Option<&str>) -> bool {
        value.is_none_or(|v| {
            v.trim().is_empty()
                || matches!(self, Self::RightsStatus) && matches!(v, "unknown" | "unverified")
        })
    }

    pub(crate) fn read(self, tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<String>> {
        Ok(tx
            .prepare_cached(&format!(
                "SELECT {} FROM asset_rights WHERE asset_id=?1",
                self.column()
            ))?
            .query_row([id], |r| r.get::<_, Option<String>>(0))
            .optional()?
            .flatten())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Edit {
    pub field: Field,
    pub before: Option<String>,
    pub after: String,
}

impl Edit {
    fn before(&self, existed: bool) -> Option<&str> {
        if existed {
            self.before.as_deref()
        } else if matches!(self.field, Field::RightsStatus) {
            Some("unknown")
        } else {
            Some("")
        }
    }
}

pub(crate) fn clock(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT updated_at FROM asset_rights WHERE asset_id=?1",
        [id],
        |r| r.get(0),
    )
    .optional()
}

pub(crate) fn matches(
    tx: &Transaction<'_>,
    id: &str,
    edits: &[Edit],
    after: bool,
    existed: bool,
) -> rusqlite::Result<bool> {
    let exists = clock(tx, id)?.is_some();
    if !exists {
        return Ok(!after && !existed);
    }
    for edit in edits {
        let expected = if after {
            Some(edit.after.as_str())
        } else {
            edit.before(existed)
        };
        if edit.field.read(tx, id)?.as_deref() != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn apply(
    tx: &Transaction<'_>,
    id: &str,
    edits: &[Edit],
    reverse: bool,
    existed: bool,
    device: &str,
) -> Result<(), IpcError> {
    validate_uuid(id)?;
    validate_uuid(device)?;
    let previous = clock(tx, id)?;
    let next = next_local_clock(previous)?;
    if previous.is_none() {
        tx.execute(
            "INSERT INTO asset_rights(asset_id,updated_at,device_id) VALUES(?1,?2,?3)",
            params![id, next, device],
        )?;
    }
    for edit in edits {
        let col = edit.field.column();
        let before = edit.before(existed);
        let after = Some(edit.after.as_str());
        let (from, to) = if reverse {
            (after, before)
        } else {
            (before, after)
        };
        let changed = tx.execute(
            &format!(
                "UPDATE asset_rights SET {col}=?1, updated_at=?2, device_id=?3
                 WHERE asset_id=?4 AND {col} IS ?5"
            ),
            params![to, next, device, id, from],
        )?;
        if changed != 1 {
            return Err(conflict());
        }
    }
    if reverse && !existed {
        // A row created by the batch can disappear only if it still holds no other information.
        tx.execute(
            "DELETE FROM asset_rights WHERE asset_id=?1 AND license_status='unknown'
             AND source_platform='' AND author_name='' AND source_url='' AND source_asset_id=''
             AND license_label='' AND downloaded_at IS NULL AND certificate_text=''
             AND certificate_saved_at IS NULL",
            [id],
        )?;
    }
    Ok(())
}

pub(crate) fn conflict() -> IpcError {
    IpcError::new(
        "mcp_rights_conflict",
        "素材位置或已填版权字段已变化，未执行本批操作。",
    )
}
