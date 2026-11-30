// 职责：查询文件夹操作涉及的在线位置，并在 SQLite 中保留素材身份。
// 输入：挂载 UUID、经过验证的绝对键或素材 UUID、变更后的路径。
// 输出：准确关联、计数和原子位置更新；不改素材与同步元数据。
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::AppDb;
use crate::models::IpcError;

pub(crate) struct FolderLocation {
    pub asset_id: String,
    pub root_id: String,
    pub rel_path: String,
    pub path_key: String,
}

#[derive(Clone)]
pub(crate) struct LocationChange {
    pub asset_id: String,
    pub old_key: String,
    pub path_key: String,
    pub rel_path: String,
    pub missing: bool,
}

impl AppDb {
    pub(crate) fn folder_locations(
        &self,
        root_id: &str,
        key: &str,
        directory: bool,
        missing: bool,
    ) -> Result<Vec<FolderLocation>, IpcError> {
        let (start, end) = (format!("{key}/"), format!("{key}0"));
        Ok(self.read(|conn| {
            let sql = if directory {
                "SELECT asset_id, root_id, rel_path, path_key FROM locations WHERE root_id=?1 AND missing=?2 AND path_key>=?3 AND path_key<?4"
            } else {
                "SELECT asset_id, root_id, rel_path, path_key FROM locations WHERE root_id=?1 AND missing=?2 AND path_key=?3 AND ?4 IS NULL"
            };
            let mut stmt = conn.prepare(sql)?;
            let (low, high) = if directory { (start.as_str(), Some(end.as_str())) } else { (key, None) };
            let rows = stmt.query_map(params![root_id, missing, low, high], |r| Ok(FolderLocation {
                asset_id: r.get(0)?, root_id: r.get(1)?, rel_path: r.get(2)?, path_key: r.get(3)?,
            }))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?)
    }

    pub(crate) fn online_folder_asset(
        &self,
        asset_id: &str,
    ) -> Result<Option<FolderLocation>, IpcError> {
        crate::identity::validate_uuid(asset_id)?;
        Ok(self.read(|conn| Ok(conn.query_row(
            "SELECT asset_id, root_id, rel_path, path_key FROM locations WHERE asset_id=?1 AND missing=0",
            [asset_id], |r| Ok(FolderLocation { asset_id: r.get(0)?, root_id: r.get(1)?, rel_path: r.get(2)?, path_key: r.get(3)? }),
        ).optional()?))?)
    }

    pub(crate) fn online_folder_paths(&self, root_id: &str) -> Result<Vec<String>, IpcError> {
        Ok(self.read(|conn| {
            let mut stmt =
                conn.prepare("SELECT rel_path FROM locations WHERE root_id=?1 AND missing=0")?;
            let rows = stmt.query_map([root_id], |r| r.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?)
    }

    pub(crate) fn change_locations(
        &self,
        root_id: &str,
        rows: Vec<LocationChange>,
    ) -> Result<(), IpcError> {
        if rows.is_empty() {
            return Ok(());
        }
        let root_id = root_id.to_owned();
        self.writer().execute(move |conn| {
            let txn = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            change_locations_in(&txn, &root_id, &rows)?;
            txn.commit()
        })?;
        Ok(())
    }
}

pub(crate) fn change_locations_in(
    txn: &rusqlite::Transaction<'_>,
    root_id: &str,
    rows: &[LocationChange],
) -> rusqlite::Result<()> {
    {
        let mut stmt = txn.prepare_cached(
            "UPDATE locations SET path_key=?1, rel_path=?2,
                    file_name=?3, missing=?4 WHERE asset_id=?5 AND root_id=?6 AND path_key=?7",
        )?;
        for row in rows {
            let name = row.rel_path.rsplit('/').next().unwrap_or(&row.rel_path);
            if stmt.execute(params![
                row.path_key,
                row.rel_path,
                name,
                row.missing,
                row.asset_id,
                root_id,
                row.old_key
            ])? != 1
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
    }
    Ok(())
}
