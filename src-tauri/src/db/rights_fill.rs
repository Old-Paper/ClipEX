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
        } else if !existed {
            Some(if matches!(edit.field, Field::RightsStatus) {
                "unknown"
            } else {
                ""
            })
        } else {
            edit.before.as_deref()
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
    // SQLite trim's default only trims ASCII spaces. Match the same Unicode whitespace as Rust.
    const BLANK: &str = "\t\n\u{b}\u{c}\r \u{85}\u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}";
    for edit in edits {
        let col = edit.field.column();
        let changed = if reverse {
            let original = if existed {
                edit.before.as_deref()
            } else if matches!(edit.field, Field::RightsStatus) {
                Some("unknown")
            } else {
                Some("")
            };
            tx.execute(
                &format!(
                    "UPDATE asset_rights SET {col}=?1, updated_at=?2, device_id=?3
                 WHERE asset_id=?4 AND {col} IS ?5"
                ),
                params![original, next, device, id, edit.after],
            )?
        } else {
            let unknown = if matches!(edit.field, Field::RightsStatus) {
                " OR license_status IN ('unknown','unverified')"
            } else {
                ""
            };
            tx.execute(
                &format!(
                    "UPDATE asset_rights SET {col}=?1, updated_at=?2, device_id=?3
                 WHERE asset_id=?4 AND ({col} IS NULL OR trim({col},?5)='' {unknown})"
                ),
                params![edit.after, next, device, id, BLANK],
            )?
        };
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
