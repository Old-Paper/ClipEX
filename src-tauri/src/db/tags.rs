// 职责：规范化嵌套标签，维护标签集合、在线计数和批量星级。
// 输入：AppDb、素材 UUID、标签或星级、本机身份。
// 输出：一次短事务提交后的标签列表或实际发生更改的素材数。
use std::collections::{BTreeSet, HashSet};

use rusqlite::{params, Connection, TransactionBehavior};
use unicode_normalization::UnicodeNormalization;

use super::{
    notes::{asset_not_found, unix_ms},
    AppDb,
};
use crate::{
    identity::validate_uuid,
    models::{IpcError, TagSummary},
};

impl AppDb {
    pub fn set_asset_rating(
        &self,
        asset_ids: Vec<String>,
        rating: u8,
        device_id: &str,
    ) -> Result<u32, IpcError> {
        let ids = validate_batch(asset_ids)?;
        validate_rating(rating)?;
        validate_uuid(device_id)?;
        let device = device_id.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if !all_exist(&tx, &ids)? {
                    return Ok(None);
                }
                let now = unix_ms();
                let mut changed = 0u32;
                {
                    let mut stmt = tx.prepare_cached(
                        "UPDATE assets SET rating=?2,
                    updated_at=max(updated_at+1,?3),device_id=?4 WHERE asset_id=?1 AND rating<>?2",
                    )?;
                    for id in &ids {
                        changed += stmt.execute(params![id, rating, now, device])? as u32;
                    }
                }
                tx.commit()?;
                Ok(Some(changed))
            })?
            .ok_or_else(asset_not_found)
    }

    pub fn set_asset_tags(
        &self,
        asset_id: &str,
        tags: Vec<String>,
        device_id: &str,
    ) -> Result<Vec<String>, IpcError> {
        validate_uuid(asset_id)?;
        validate_uuid(device_id)?;
        let tags: BTreeSet<String> = normalize_tags(tags)?.into_iter().collect();
        let ids = vec![asset_id.to_owned()];
        let device = device_id.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if !all_exist(&tx, &ids)? {
                    return Ok(None);
                }
                let id = &ids[0];
                let current = read_tags(&tx, id)?.into_iter().collect();
                replace_tags(&tx, id, &current, &tags, unix_ms(), &device)?;
                tx.commit()?;
                Ok(Some(tags.iter().cloned().collect()))
            })?
            .ok_or_else(asset_not_found)
    }

    pub fn batch_update_tags(
        &self,
        asset_ids: Vec<String>,
        add_tags: Vec<String>,
        remove_tags: Vec<String>,
        device_id: &str,
    ) -> Result<u32, IpcError> {
        let ids = validate_batch(asset_ids)?;
        validate_uuid(device_id)?;
        let add = normalize_tags(add_tags)?;
        let remove = normalize_tags(remove_tags)?;
        let device = device_id.to_owned();
        self.writer()
            .execute(move |conn| {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if !all_exist(&tx, &ids)? {
                    return Ok(None);
                }
                let now = unix_ms();
                let mut changed = 0;
                for id in &ids {
                    let current: BTreeSet<String> = read_tags(&tx, id)?.into_iter().collect();
                    let mut next = current.clone();
                    next.extend(add.iter().cloned());
                    for tag in &remove {
                        next.remove(tag);
                    }
                    changed += u32::from(replace_tags(&tx, id, &current, &next, now, &device)?);
                }
                tx.commit()?;
                Ok(Some(changed))
            })?
            .ok_or_else(asset_not_found)
    }

    pub fn list_tags(&self) -> Result<Vec<TagSummary>, IpcError> {
        self.list_tags_scoped(None)
    }

    pub fn list_tags_scoped(&self, root_id: Option<&str>) -> Result<Vec<TagSummary>, IpcError> {
        if let Some(id) = root_id {
            validate_uuid(id)?;
        }
        Ok(self.read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT t.tag, COUNT(l.asset_id) FROM asset_tags t
                LEFT JOIN locations l ON l.asset_id=t.asset_id AND l.missing=0
                    AND (?1 IS NULL OR l.root_id=?1)
                GROUP BY t.tag ORDER BY t.tag",
            )?;
            let rows = stmt.query_map([root_id], |r| {
                Ok(TagSummary {
                    tag: r.get(0)?,
                    asset_count: r.get(1)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })?)
    }
}

pub(crate) fn normalize_tag(tag: &str) -> Result<Option<String>, IpcError> {
    if tag.chars().any(char::is_control) {
        return Err(IpcError::new(
            "invalid_tag",
            "Tags must not contain control characters.",
        ));
    }
    let tag = tag
        .split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    Ok((!tag.is_empty()).then(|| tag.nfc().collect()))
}

pub(super) fn normalize_tags(tags: Vec<String>) -> Result<Vec<String>, IpcError> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for raw in tags {
        if let Some(tag) = normalize_tag(&raw)? {
            if seen.insert(tag.clone()) {
                normalized.push(tag);
            }
        }
    }
    Ok(normalized)
}

fn validate_batch(asset_ids: Vec<String>) -> Result<Vec<String>, IpcError> {
    if !(1..=200).contains(&asset_ids.len()) {
        return Err(IpcError::new(
            "invalid_batch",
            "Expected 1 to 200 asset IDs.",
        ));
    }
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for id in asset_ids {
        validate_uuid(&id)?;
        if seen.insert(id.clone()) {
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(super) fn validate_rating(rating: u8) -> Result<(), IpcError> {
    if rating > 5 {
        return Err(IpcError::new(
            "invalid_rating",
            "Rating must be between 0 and 5.",
        ));
    }
    Ok(())
}

fn all_exist(conn: &Connection, ids: &[String]) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM assets WHERE asset_id=?1)")?;
    for id in ids {
        if !stmt.query_row([id], |r| r.get::<_, bool>(0))? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn read_tags(conn: &Connection, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare_cached("SELECT tag FROM asset_tags WHERE asset_id=?1 ORDER BY tag")?;
    let rows = stmt.query_map([id], |r| r.get(0))?;
    rows.collect()
}

pub(crate) fn touch_label_set(
    conn: &Connection,
    id: &str,
    now: i64,
    device: &str,
) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO label_sets(asset_id,updated_at,device_id) VALUES(?1,?2,?3)
        ON CONFLICT(asset_id) DO UPDATE SET updated_at=max(label_sets.updated_at+1,excluded.updated_at),
        device_id=excluded.device_id", params![id, now, device])?;
    Ok(())
}

pub(super) fn replace_tags(
    conn: &Connection,
    id: &str,
    current: &BTreeSet<String>,
    next: &BTreeSet<String>,
    now: i64,
    device: &str,
) -> rusqlite::Result<bool> {
    if current == next {
        return Ok(false);
    }
    touch_label_set(conn, id, now, device)?;
    let mut delete = conn.prepare_cached("DELETE FROM asset_tags WHERE asset_id=?1 AND tag=?2")?;
    for tag in current.difference(next) {
        delete.execute(params![id, tag])?;
    }
    let mut insert = conn.prepare_cached("INSERT INTO asset_tags(asset_id,tag) VALUES(?1,?2)")?;
    for tag in next.difference(current) {
        insert.execute(params![id, tag])?;
    }
    Ok(true)
}
