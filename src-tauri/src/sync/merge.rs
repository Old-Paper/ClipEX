// 职责：导出并验证 v1 元数据快照，按素材收敛并保全落选版本。
// 输入：AppDb、可信本机库身份、快照 JSON、私有快照与冲突目录。
// 输出：原子发布的 JSON、合并统计或包含失败原因的错误。
mod conflicts;
mod copyright_badge;
mod json;
mod portable;
mod record;
#[path = "rights_payload.rs"]
mod rights;
mod snapshot;

use std::{cmp::Ordering, collections::BTreeMap, path::Path};

use rusqlite::{Connection, TransactionBehavior};

use crate::{
    db::{
        next_note_version, rights as db_rights,
        sync_meta::{self, Data, Kind, SyncRow, NOTE_LWW_CLOCK_KEY},
        AppDb, DbError,
    },
    models::AssetRights,
};

use super::folder_order_payload::SyncedFolderOrderGroup;
pub use conflicts::list_sync_conflicts;
use record::Record;
pub use snapshot::export_metadata_snapshot;
pub(super) use snapshot::export_with_extensions;

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("invalid metadata snapshot: {0}")]
    Invalid(&'static str),
    #[error("unsupported metadata schema version {0}")]
    UnsupportedVersion(u64),
    #[error("metadata snapshot belongs to another library")]
    WrongLibrary,
    #[error("record clock is more than five minutes ahead; check device clocks")]
    FutureClock,
    #[error("metadata snapshot exceeds 64 MiB")]
    SizeLimit,
    #[error("metadata snapshot exceeds 250000 records")]
    RecordLimit,
    #[error("asset rights extension exceeds 4096 records")]
    RightsEntryLimit,
    #[error("asset rights extension exceeds its byte limit")]
    RightsSizeLimit,
    #[error("metadata JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("metadata I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub applied: usize,
    pub unchanged: usize,
    pub conflicts: usize,
}

pub fn merge_metadata_snapshot(
    db: &AppDb,
    expected_library_id: &str,
    json: &[u8],
    conflict_dir: &Path,
    now_ms: i64,
) -> Result<MergeReport, MergeError> {
    let snapshot = snapshot::validate(expected_library_id, None, json, now_ms)?;
    apply(
        db,
        snapshot.groups,
        snapshot.rights,
        conflict_dir,
        expected_library_id,
    )
}

/// Merge a committed cloud snapshot only when its identity matches the remote object names.
pub fn merge_metadata_snapshot_checked(
    db: &AppDb,
    expected_library_id: &str,
    expected_device_id: &str,
    expected_snapshot_id: &str,
    json: &[u8],
    conflict_dir: &Path,
    now_ms: i64,
) -> Result<MergeReport, MergeError> {
    merge_with_extensions(
        db,
        expected_library_id,
        (expected_device_id, expected_snapshot_id),
        json,
        conflict_dir,
        now_ms,
    )
    .map(|(report, _)| report)
}

pub(super) fn merge_with_extensions(
    db: &AppDb,
    library: &str,
    object: (&str, &str),
    json: &[u8],
    conflict_dir: &Path,
    now_ms: i64,
) -> Result<(MergeReport, Vec<SyncedFolderOrderGroup>), MergeError> {
    let snapshot = snapshot::validate(library, Some(object), json, now_ms)?;
    Ok((
        apply(db, snapshot.groups, snapshot.rights, conflict_dir, library)?,
        snapshot.orders,
    ))
}

type Groups = BTreeMap<String, Vec<Record>>;

fn apply(
    db: &AppDb,
    groups: Groups,
    rights: Vec<AssetRights>,
    dir: &Path,
    library: &str,
) -> Result<MergeReport, MergeError> {
    let dir = dir.to_owned();
    let library = library.to_owned();
    db.writer().execute(move |conn| {
        match apply_snapshot(conn, &groups, &rights, &dir, &library) {
            Err(MergeError::Sqlite(err)) => Err(err), // Preserve the writer's BUSY retries.
            result => Ok(result),
        }
    })?
}

fn apply_snapshot(
    conn: &mut Connection,
    groups: &Groups,
    rights: &[AssetRights],
    dir: &Path,
    library: &str,
) -> Result<MergeReport, MergeError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let external_references = groups
        .iter()
        .filter_map(|(id, records)| (records[0].kind() != Kind::Asset).then_some(id.as_str()));
    if !sync_meta::check_references(&tx, external_references)? {
        return Err(MergeError::Invalid(
            "note or labels reference an unknown asset",
        ));
    }
    let mut counts = MergeReport::default();
    for remote in groups.values().flatten() {
        let local = sync_meta::read_record(&tx, remote.kind(), &remote.row.asset_id)?
            .map(Record::from_local)
            .transpose()?;
        let mut applied = false;
        if let Some(local) = &local {
            let ordering = remote.key().cmp(&local.key());
            if ordering != Ordering::Equal && remote.hash != local.hash {
                let loser = if ordering == Ordering::Greater {
                    local
                } else {
                    remote
                };
                conflicts::archive(dir, library, loser)?;
                counts.conflicts += 1;
            }
            if ordering == Ordering::Greater {
                sync_meta::write_record(&tx, &stored_winner(remote, local)?)?;
                applied = true;
            }
        } else {
            sync_meta::write_record(&tx, &remote.row)?;
            applied = true;
        }
        if let Some(badge) = &remote.badge {
            if badge.wins(local.as_ref().and_then(|record| record.badge.as_ref())) {
                sync_meta::apply_copyright_status(
                    &tx,
                    &remote.row.asset_id,
                    badge.status,
                    &serde_json::to_string(&badge.raw)?,
                )?;
                applied = true;
            }
        }
        if applied {
            counts.applied += 1;
        } else {
            counts.unchanged += 1;
        }
    }
    for row in rights {
        db_rights::apply_lww(&tx, row)?;
    }
    tx.commit()?;
    Ok(counts)
}

fn stored_winner(remote: &Record, local: &Record) -> Result<SyncRow, MergeError> {
    let mut winner = remote.row.clone();
    let mut extra = portable::retain_local(&local.row.extra_json, &winner.extra_json)?;
    if let Some(badge) = &local.badge {
        extra.insert(copyright_badge::KEY.into(), badge.raw.clone());
    }
    if let (Data::Note(incoming), Data::Note(previous), Some(revision)) =
        (&winner.data, &local.row.data, local.note_revision)
    {
        let clock = winner.updated_at;
        winner.updated_at = if incoming == previous {
            clock.max(revision)
        } else {
            next_note_version(clock, Some(revision))
                .map_err(|_| MergeError::Invalid("note version exhausted"))?
        };
        // Keep the original LWW key for export and subsequent merges. Increasing that
        // clock on a tie would change the winner of a later three-device exchange.
        extra.remove(NOTE_LWW_CLOCK_KEY);
        if winner.updated_at != clock {
            extra.insert(NOTE_LWW_CLOCK_KEY.into(), clock.into());
        }
    }
    winner.extra_json = serde_json::to_string(&extra)?;
    Ok(winner)
}

fn valid_id(value: &str) -> Result<(), MergeError> {
    crate::identity::validate_uuid(value)
        .map_err(|_| MergeError::Invalid("expected canonical lowercase UUID v4"))
}
