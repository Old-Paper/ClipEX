// 职责：仅将已验证且唯一的待补齐内容归还原素材身份。
// 输入：已核对当前工作代次的写事务、暂定 UUID、根、字节数和 fp1。
// 输出：保留原 UUID 和用户数据的可选配对；不读取磁盘或缓存。
use rusqlite::{params, Connection, OptionalExtension};

use super::enrichment::PENDING_FINGERPRINT;

#[cfg(test)]
#[path = "fast_rebind_tests.rs"]
mod tests;

pub(super) fn try_rebind(
    tx: &Connection,
    provisional: &str,
    root_id: &str,
    size: i64,
    fingerprint: &str,
) -> rusqlite::Result<Option<String>> {
    let Some(digest) = fingerprint.strip_prefix("fp1:") else {
        return Ok(None);
    };
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Ok(None);
    }
    // Absence of user data is proved inside the same transaction as the swap.
    // Another unresolved observation of this size in the scan could be a copy.
    let eligible: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM locations p JOIN assets a USING(asset_id)
           WHERE p.asset_id=?1 AND p.root_id=?2 AND p.missing=0 AND p.fast_rebind_state=1
             AND a.fingerprint=?3 AND a.size_bytes=?4 AND a.rating=0 AND a.extra_json='{}'
             AND a.copyright_status IS NULL
             AND NOT EXISTS (SELECT 1 FROM notes WHERE asset_id=?1)
             AND NOT EXISTS (SELECT 1 FROM label_sets WHERE asset_id=?1)
             AND NOT EXISTS (SELECT 1 FROM asset_rights WHERE asset_id=?1)
             AND NOT EXISTS (SELECT 1 FROM asset_ai WHERE asset_id=?1)
             AND NOT EXISTS (SELECT 1 FROM assets b JOIN locations q USING(asset_id)
               WHERE b.size_bytes=?4 AND b.fingerprint=?3 AND q.asset_id!=?1
                 AND q.root_id=?2 AND q.missing=0))",
        params![provisional, root_id, PENDING_FINGERPRINT, size],
        |r| r.get(0),
    )?;
    if !eligible {
        return Ok(None);
    }
    let old: Option<String> = tx
        .query_row(
            "SELECT a.asset_id FROM assets a LEFT JOIN locations l USING(asset_id)
          WHERE a.size_bytes=?1 AND a.fingerprint=?2
            AND ((l.root_id=?3 AND l.missing=1 AND l.fast_rebind_state=1)
                  OR (l.asset_id IS NULL AND a.copyright_status IS NOT NULL))
            AND NOT EXISTS (SELECT 1 FROM assets b WHERE b.size_bytes=?1
              AND b.fingerprint=?2 AND b.asset_id!=a.asset_id)",
            params![size, fingerprint, root_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(old) = old else {
        return Ok(None);
    };
    tx.execute("DELETE FROM locations WHERE asset_id=?1", [&old])?;
    tx.execute(
        "UPDATE locations SET asset_id=?1,fast_rebind_state=0 WHERE asset_id=?2",
        params![old, provisional],
    )?;
    tx.execute(
        "INSERT INTO media_meta(asset_id,media_type,ext,thumb_status,indexed_at)
        SELECT ?1,media_type,ext,'pending',indexed_at FROM media_meta WHERE asset_id=?2
        ON CONFLICT(asset_id) DO UPDATE SET media_type=excluded.media_type,ext=excluded.ext,
        thumb_status='pending',indexed_at=max(media_meta.indexed_at+1,excluded.indexed_at)",
        params![old, provisional],
    )?;
    tx.execute("DELETE FROM assets WHERE asset_id=?1", [provisional])?;
    Ok(Some(old))
}
