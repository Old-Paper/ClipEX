// 职责：在同一写事务捕获准确元数据并验证回放的预期值。
// 输入：素材选择、评分或标签变更、前后值与本机身份。
// 输出：已提交的变更回执；任意项冲突时无部分写入。
use super::{notes::unix_ms, tags, AppDb};
use crate::{
    identity::validate_uuid,
    models::{AssetEdit, AssetEditReceipt, AssetEditValue, IpcError},
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::{BTreeSet, HashSet};

const MAX_EDITS: usize = 25_000;
pub(super) fn validate(
    ids: impl ExactSizeIterator<Item = impl AsRef<str>>,
    device: &str,
) -> Result<(), IpcError> {
    validate_uuid(device)?;
    if !(1..=MAX_EDITS).contains(&ids.len()) {
        return Err(IpcError::new("invalid_batch", "一次最多编辑 25000 项。"));
    }
    let mut seen = HashSet::new();
    for id in ids {
        let id = id.as_ref();
        validate_uuid(id)?;
        if !seen.insert(id.to_owned()) {
            return Err(IpcError::new("invalid_batch", "素材有重复项。"));
        }
    }
    Ok(())
}

fn read(conn: &Connection, id: &str, rating: bool) -> rusqlite::Result<Option<AssetEditValue>> {
    let Some(current) = conn
        .query_row("SELECT rating FROM assets WHERE asset_id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?
    else {
        return Ok(None);
    };
    Ok(Some(if rating {
        AssetEditValue::Rating(current)
    } else {
        AssetEditValue::Tags(tags::read_tags(conn, id)?)
    }))
}

fn write(
    conn: &Connection,
    id: &str,
    before: &AssetEditValue,
    after: &AssetEditValue,
    now: i64,
    device: &str,
) -> rusqlite::Result<()> {
    match (before, after) {
        (AssetEditValue::Rating(_), AssetEditValue::Rating(rating)) => {
            conn.execute("UPDATE assets SET rating=?2,updated_at=max(updated_at+1,?3),device_id=?4 WHERE asset_id=?1",
                params![id, rating, now, device])?;
        }
        (AssetEditValue::Tags(a), AssetEditValue::Tags(b)) => {
            tags::replace_tags(
                conn,
                id,
                &a.iter().cloned().collect(),
                &b.iter().cloned().collect(),
                now,
                device,
            )?;
        }
        _ => unreachable!("validate receipt first"),
    }
    Ok(())
}

fn mismatch() -> IpcError {
    IpcError::new("asset_edit_conflict", "素材已变化，未执行该操作。")
}

impl AppDb {
    pub fn edit_assets_recorded(
        &self,
        ids: Vec<String>,
        change: AssetEdit,
        device: &str,
    ) -> Result<Vec<AssetEditReceipt>, IpcError> {
        validate(ids.iter(), device)?;
        let (rating, add, remove) = match change {
            AssetEdit::Rating { rating } => {
                tags::validate_rating(rating)?;
                (Some(rating), Vec::new(), Vec::new())
            }
            AssetEdit::Tags { add, remove } => (
                None,
                tags::normalize_tags(add)?,
                tags::normalize_tags(remove)?,
            ),
        };
        let device = device.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let now = unix_ms();
                let mut receipts = Vec::new();
                for asset_id in &ids {
                    let Some(before) = read(&tx, &asset_id, rating.is_some())? else {
                        return Ok(None);
                    };
                    let after = match &before {
                        AssetEditValue::Rating(_) => {
                            AssetEditValue::Rating(rating.expect("rating operation"))
                        }
                        AssetEditValue::Tags(current) => {
                            let mut next: BTreeSet<_> =
                                current.iter().chain(&add).cloned().collect();
                            for tag in &remove {
                                next.remove(tag);
                            }
                            AssetEditValue::Tags(next.into_iter().collect())
                        }
                    };
                    if before != after {
                        write(&tx, &asset_id, &before, &after, now, &device)?;
                        receipts.push(AssetEditReceipt {
                            asset_id: asset_id.clone(),
                            before,
                            after,
                        });
                    }
                }
                tx.commit()?;
                Ok(Some(receipts))
            })?
            .ok_or_else(mismatch)
    }

    pub fn replay_asset_edits(
        &self,
        receipts: Vec<AssetEditReceipt>,
        reverse: bool,
        device: &str,
    ) -> Result<(), IpcError> {
        validate(receipts.iter().map(|receipt| &receipt.asset_id), device)?;
        for receipt in &receipts {
            match (&receipt.before, &receipt.after) {
                (AssetEditValue::Rating(a), AssetEditValue::Rating(b)) => {
                    tags::validate_rating(*a)?;
                    tags::validate_rating(*b)?;
                }
                (AssetEditValue::Tags(a), AssetEditValue::Tags(b)) => {
                    for values in [a, b] {
                        if values.windows(2).any(|w| w[0] >= w[1])
                            || tags::normalize_tags(values.clone())? != *values
                        {
                            return Err(IpcError::new("invalid_tags", "无效的标签回执。"));
                        }
                    }
                }
                _ => return Err(IpcError::new("invalid_edit", "无效的编辑回执。")),
            }
        }
        let device = device.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let now = unix_ms();
                for AssetEditReceipt {
                    asset_id,
                    before,
                    after,
                } in &receipts
                {
                    let (expected, target) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    if read(
                        &tx,
                        &asset_id,
                        matches!(expected, AssetEditValue::Rating(_)),
                    )?
                    .as_ref()
                        != Some(expected)
                    {
                        return Ok(false);
                    }
                    if expected != target {
                        write(&tx, &asset_id, &expected, &target, now, &device)?;
                    }
                }
                tx.commit()?;
                Ok(true)
            })?
            .then_some(())
            .ok_or_else(mismatch)
    }
}
