// 职责：在单写者事务内编辑版权记录与绑定凭证，并共享快照读写。
// 输入：已索引的素材 UUID、来源键、用户文本或已解析的快照版权行。
// 输出：经验证的版权 DTO、原子凭证绑定或明确的未找到／冲突错误。
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use super::{
    notes::{asset_not_found, unix_ms},
    AppDb,
};
use crate::{
    identity::validate_uuid,
    models::{
        validate_certificate, validate_source_key, AssetRights, IpcError, LicenseStatus,
        SaveAssetRightsRequest, MAX_RIGHTS_MS,
    },
};

#[path = "rights_portal.rs"]
mod portal;
#[path = "rights_fill.rs"]
pub(crate) mod fill;

fn next_local_clock(previous: Option<i64>) -> Result<i64, IpcError> {
    let now = unix_ms();
    let clock = previous.map_or(now, |at| now.max(at.saturating_add(1)));
    if clock > MAX_RIGHTS_MS {
        return Err(IpcError::new(
            "rights_clock_exhausted",
            "Cannot advance the rights record clock.",
        ));
    }
    Ok(clock)
}

const SELECT: &str = "SELECT asset_id,license_status,source_platform,author_name,source_url,
    source_asset_id,license_label,downloaded_at,certificate_text,certificate_saved_at,updated_at,
    device_id FROM asset_rights";

impl AppDb {
    pub fn get_asset_rights(&self, asset_id: &str) -> Result<Option<AssetRights>, IpcError> {
        validate_uuid(asset_id)?;
        self.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            if !asset_exists(&tx, asset_id)? {
                return Ok(Err(asset_not_found()));
            }
            let rights = read_record(&tx, asset_id)?;
            tx.commit()?;
            Ok(Ok(rights))
        })?
    }

    pub(crate) fn stored_asset_source_url(
        &self,
        asset_id: &str,
    ) -> Result<Option<String>, IpcError> {
        validate_uuid(asset_id)?;
        self.read(|conn| {
            let source = conn
                .query_row(
                    "SELECT x.source_url FROM assets a LEFT JOIN asset_rights x USING(asset_id)
                     WHERE a.asset_id=?1",
                    [asset_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?;
            Ok(source.ok_or_else(asset_not_found))
        })?
    }

    pub fn save_asset_rights(
        &self,
        request: SaveAssetRightsRequest,
        device_id: &str,
    ) -> Result<AssetRights, IpcError> {
        validate_uuid(&request.asset_id)?;
        validate_uuid(device_id)?;
        let draft = AssetRights {
            asset_id: request.asset_id,
            license_status: request.license_status,
            source_platform: request.source_platform,
            author_name: request.author_name,
            source_url: request.source_url,
            source_asset_id: request.source_asset_id,
            license_label: request.license_label,
            downloaded_at: request.downloaded_at,
            device_id: device_id.to_owned(),
            ..AssetRights::default()
        };
        draft.validate_source_fields()?;
        if let Some(text) = request.certificate_text.as_deref() {
            validate_certificate(text)?;
        }
        self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !asset_exists(&tx, &draft.asset_id)? {
                return Ok(Err(asset_not_found()));
            }
            let prior = read_record(&tx, &draft.asset_id)?;
            commit_local(
                tx,
                draft.clone(),
                prior.as_ref(),
                request.certificate_text.as_deref(),
            )
        })?
    }

    /// Exact, case-sensitive lookup; multiple matching assets are possible.
    pub fn find_asset_rights_by_platform_id(
        &self,
        platform: &str,
        source_asset_id: &str,
    ) -> Result<Vec<AssetRights>, IpcError> {
        validate_lookup(platform, source_asset_id)?;
        Ok(self.read(|conn| Ok(find_records(conn, platform, source_asset_id, i64::MAX)?))?)
    }

}

fn commit_local(
    tx: Transaction<'_>,
    mut draft: AssetRights,
    prior: Option<&AssetRights>,
    certificate_text: Option<&str>,
) -> rusqlite::Result<Result<AssetRights, IpcError>> {
    let previous_text = prior.map_or("", |row| row.certificate_text.as_str());
    let text = certificate_text.unwrap_or(previous_text);
    draft.updated_at = match next_local_clock(prior.map(|row| row.updated_at)) {
        Ok(clock) => clock,
        Err(error) => return Ok(Err(error)),
    };
    draft.certificate_saved_at = match text {
        "" => None,
        same if same == previous_text => prior.and_then(|row| row.certificate_saved_at),
        _ => Some(draft.updated_at),
    };
    draft.certificate_text = text.to_owned();
    if let Err(error) = draft.validate() {
        return Ok(Err(error));
    }
    write_record(&tx, &draft)?;
    tx.commit()?;
    Ok(Ok(draft))
}

fn asset_exists(conn: &Connection, asset_id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM assets WHERE asset_id=?1)",
        [asset_id],
        |r| r.get(0),
    )
}

fn validate_lookup(platform: &str, source_asset_id: &str) -> Result<(), IpcError> {
    validate_source_key(platform, source_asset_id)?;
    if platform.trim().is_empty() || source_asset_id.trim().is_empty() {
        return Err(IpcError::new(
            "invalid_rights_source_key",
            "Source lookup requires a platform and asset ID.",
        ));
    }
    Ok(())
}

fn find_records(
    conn: &Connection,
    platform: &str,
    source_asset_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<AssetRights>> {
    let mut stmt = conn.prepare_cached(&format!(
        "{SELECT} WHERE source_platform=?1 AND source_asset_id=?2 ORDER BY asset_id LIMIT ?3"
    ))?;
    let rows = stmt.query_map(params![platform, source_asset_id, limit], read_row)?;
    rows.collect()
}

pub(crate) fn visit_records<E: From<rusqlite::Error>>(
    conn: &Connection,
    mut visit: impl FnMut(AssetRights) -> Result<(), E>,
) -> Result<(), E> {
    let mut stmt = conn.prepare_cached(&format!("{SELECT} ORDER BY asset_id"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        visit(read_row(row)?)?;
    }
    Ok(())
}

pub(crate) fn read_record(
    conn: &Connection,
    asset_id: &str,
) -> rusqlite::Result<Option<AssetRights>> {
    conn.prepare_cached(&format!("{SELECT} WHERE asset_id=?1"))?
        .query_row([asset_id], read_row)
        .optional()
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<AssetRights> {
    let status: String = row.get(1)?;
    let license_status = LicenseStatus::from_token(&status).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            "invalid rights status".into(),
        )
    })?;
    Ok(AssetRights {
        asset_id: row.get(0)?,
        license_status,
        source_platform: row.get(2)?,
        author_name: row.get(3)?,
        source_url: row.get(4)?,
        source_asset_id: row.get(5)?,
        license_label: row.get(6)?,
        downloaded_at: row.get(7)?,
        certificate_text: row.get(8)?,
        certificate_saved_at: row.get(9)?,
        updated_at: row.get(10)?,
        device_id: row.get(11)?,
    })
}

pub(crate) fn apply_lww(tx: &Transaction<'_>, row: &AssetRights) -> rusqlite::Result<bool> {
    row.validate()
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    write_record(tx, row)
}

fn write_record(tx: &Transaction<'_>, row: &AssetRights) -> rusqlite::Result<bool> {
    tx.execute(
        "INSERT INTO asset_rights(asset_id,license_status,source_platform,author_name,source_url,
            source_asset_id,license_label,downloaded_at,certificate_text,certificate_saved_at,
            updated_at,device_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(asset_id) DO UPDATE SET license_status=excluded.license_status,
            source_platform=excluded.source_platform,author_name=excluded.author_name,
            source_url=excluded.source_url,source_asset_id=excluded.source_asset_id,
            license_label=excluded.license_label,downloaded_at=excluded.downloaded_at,
            certificate_text=excluded.certificate_text,certificate_saved_at=excluded.certificate_saved_at,
            updated_at=excluded.updated_at,device_id=excluded.device_id
         WHERE (excluded.updated_at,excluded.device_id) > (asset_rights.updated_at,asset_rights.device_id)",
        params![
            row.asset_id, row.license_status.as_str(), row.source_platform, row.author_name,
            row.source_url, row.source_asset_id, row.license_label, row.downloaded_at,
            row.certificate_text, row.certificate_saved_at, row.updated_at, row.device_id,
        ],
    ).map(|changed| changed != 0)
}
