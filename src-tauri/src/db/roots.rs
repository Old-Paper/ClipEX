// 职责：管理本机挂载根，串行拒绝重叠挂载并复用相同根的 UUID。
// 输入：本机选中的目录、应用私有目录与根 UUID。
// 输出：持久化根记录、对外根列表及内部扫描上下文。
use std::path::Path;

use rusqlite::{params, OptionalExtension, TransactionBehavior};
use uuid::Uuid;

use super::AppDb;
use crate::identity::validate_uuid;
use crate::media::paths::{keys_overlap, validate_root, ValidatedRoot};
use crate::models::{IpcError, RootInfo};

#[derive(Clone)]
pub(crate) struct MediaRoot {
    pub(crate) root_id: String,
    pub(crate) display_path: String,
    pub(crate) path_key: String,
}

impl AppDb {
    pub fn add_root(&self, selected: &Path, app_data: &Path) -> Result<RootInfo, IpcError> {
        self.add_validated_root(validate_root(selected, app_data)?)
    }

    pub(crate) fn add_validated_root(
        &self,
        candidate: ValidatedRoot,
    ) -> Result<RootInfo, IpcError> {
        let root_id = Uuid::new_v4().to_string();
        let outcome = self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            {
                let mut stmt = tx.prepare("SELECT root_id, display_path, path_key FROM roots")?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let key: String = row.get(2)?;
                    if key == candidate.path_key {
                        return Ok(Some(RootInfo {
                            root_id: row.get(0)?,
                            display_path: row.get(1)?,
                        }));
                    }
                    if keys_overlap(&key, &candidate.path_key) {
                        return Ok(None);
                    }
                }
            }
            tx.execute(
                "INSERT INTO roots (root_id, display_path, path_key) VALUES (?1, ?2, ?3)",
                params![root_id, candidate.display_path, candidate.path_key],
            )?;
            tx.commit()?;
            Ok(Some(RootInfo {
                root_id: root_id.clone(),
                display_path: candidate.display_path.clone(),
            }))
        })?;
        outcome.ok_or_else(|| {
            IpcError::new("root_overlap", "The directory overlaps an existing mount.")
        })
    }

    /// Detach location rows only; asset identity and all asset metadata remain local.
    pub(crate) fn detach_root(&self, root_id: &str) -> Result<(), IpcError> {
        let id = root_id.to_owned();
        let removed = self.writer().execute(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute("DELETE FROM locations WHERE root_id=?1", [&id])?;
            let removed = tx.execute("DELETE FROM roots WHERE root_id=?1", [&id])?;
            tx.commit()?;
            Ok(removed != 0)
        })?;
        if !removed {
            return Err(IpcError::new("root_not_found", "Unknown mounted root"));
        }
        Ok(())
    }

    pub fn list_roots(&self) -> Result<Vec<RootInfo>, IpcError> {
        Ok(self.read(|conn| {
            let mut stmt =
                conn.prepare("SELECT root_id, display_path FROM roots ORDER BY path_key")?;
            let rows = stmt.query_map([], |row| {
                Ok(RootInfo {
                    root_id: row.get(0)?,
                    display_path: row.get(1)?,
                })
            })?;
            let roots = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(roots)
        })?)
    }

    pub(crate) fn get_root(&self, root_id: &str) -> Result<Option<MediaRoot>, IpcError> {
        validate_uuid(root_id)?;
        Ok(self.read(|conn| {
            let root = conn
                .query_row(
                    "SELECT root_id, display_path, path_key FROM roots WHERE root_id = ?1",
                    [root_id],
                    |row| {
                        Ok(MediaRoot {
                            root_id: row.get(0)?,
                            display_path: row.get(1)?,
                            path_key: row.get(2)?,
                        })
                    },
                )
                .optional()?;
            Ok(root)
        })?)
    }

    /// All persisted roots with their stored keys; callers must re-validate before use.
    pub(crate) fn mounted_roots(&self) -> Result<Vec<MediaRoot>, IpcError> {
        Ok(self.read(|conn| {
            let mut stmt = conn
                .prepare("SELECT root_id, display_path, path_key FROM roots ORDER BY path_key")?;
            let rows = stmt.query_map([], |row| {
                Ok(MediaRoot {
                    root_id: row.get(0)?,
                    display_path: row.get(1)?,
                    path_key: row.get(2)?,
                })
            })?;
            let roots = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(roots)
        })?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roots_reuse_identity_and_reject_nested_paths_without_hiding_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let private = base.join("app");
        let db_path = private.join("library.db");
        let roots = base.join("roots");
        let media = roots.join("media");
        let child = media.join("child");
        let sibling = roots.join("media-backup");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir(&sibling).unwrap();

        let db = AppDb::open(&db_path).unwrap();
        let added = db.add_root(&media, &private).unwrap();
        let again = db.add_root(&media, &private).unwrap();
        assert_eq!(added.root_id, again.root_id);
        assert!(db.add_root(&child, &private).is_err());
        assert!(db.add_root(&roots, &private).is_err());
        assert!(db.add_root(&base, &private).is_err());
        db.add_root(&sibling, &private).unwrap();
        assert_eq!(db.list_roots().unwrap().len(), 2);
        assert!(db.get_root("not-a-uuid").is_err());
        drop(db);

        let reopened = AppDb::open(&db_path).unwrap();
        let mounted = reopened.get_root(&added.root_id).unwrap().unwrap();
        assert_eq!(mounted.root_id, added.root_id);
        assert_eq!(mounted.display_path, added.display_path);
        assert_eq!(
            mounted.path_key,
            crate::media::paths::path_key(&media).unwrap()
        );
    }
}
