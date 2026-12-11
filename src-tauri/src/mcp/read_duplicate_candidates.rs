// 职责：读取在线库查重候选和索引证据。
// 输入：在线根与重复检测模式。
// 输出：按索引证据初步分组的候选，以及缺少指纹的计数。
use std::{collections::BTreeMap, path::Path};

use serde_json::json;

use super::super::validate_relative;
use super::{normalized_name, Asset, Candidate, Key, MediaKey, Mode};
use crate::{
    db::{enrichment::PENDING_FINGERPRINT, AppDb, MediaRoot},
    identity::validate_uuid,
    models::IpcError,
};

pub(super) fn candidates(
    db: &AppDb,
    roots: &[MediaRoot],
    mode: Mode,
) -> Result<(BTreeMap<Key, Vec<Candidate>>, usize), IpcError> {
    let scope = json!(roots.iter().map(|r| &r.root_id).collect::<Vec<_>>()).to_string();
    Ok(db.read(|conn| {
        let mut groups: BTreeMap<Key, Vec<Candidate>> = BTreeMap::new();
        let mut missing_hash = 0;
        let mut query = conn.prepare(
            "SELECT a.asset_id,l.rel_path,a.size_bytes,m.duration_ms,a.fingerprint,l.root_id,
                    COALESCE(m.media_type,'other'),m.video_codec,m.width,m.height
             FROM locations l JOIN assets a USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
             WHERE l.missing=0 AND l.root_id IN (SELECT value FROM json_each(?1))
             ORDER BY a.size_bytes,m.duration_ms,a.asset_id",
        )?;
        let mut rows = query.query([&scope])?;
        while let Some(row) = rows.next()? {
            let asset_id: String = row.get(0)?;
            let relative_path: String = row.get(1)?;
            if validate_uuid(&asset_id).is_err()
                || relative_path.is_empty()
                || validate_relative(&relative_path).is_err()
            {
                continue;
            }
            let size = row.get(2)?;
            let duration_ms: Option<u64> = row.get(3)?;
            let key = match mode {
                Mode::Hash => {
                    let fp: String = row.get(4)?;
                    if fp.trim().is_empty() || fp == PENDING_FINGERPRINT {
                        missing_hash += 1;
                        continue;
                    }
                    Key::Hash(size, fp)
                }
                Mode::SizeDuration => {
                    if duration_ms.is_none() {
                        continue;
                    }
                    let Some(extension) = Path::new(&relative_path)
                        .extension()
                        .and_then(|ext| ext.to_str())
                    else {
                        continue;
                    };
                    let width: Option<u32> = row.get(8)?;
                    let height: Option<u32> = row.get(9)?;
                    Key::Media(MediaKey {
                        size,
                        kind: row.get(6)?,
                        extension: extension.to_ascii_lowercase(),
                        codec: row
                            .get::<_, Option<String>>(7)?
                            .map(|codec| codec.to_ascii_lowercase()),
                        dimensions: width.zip(height),
                    })
                }
                Mode::NamePattern => Key::Name(normalized_name(&relative_path)),
            };
            groups.entry(key).or_default().push(Candidate {
                asset: Asset {
                    asset_id,
                    relative_path,
                    size,
                    duration: duration_ms.map(|v| v as f64 / 1000.0),
                },
                root_id: row.get(5)?,
                duration_ms,
            });
        }
        Ok((groups, missing_hash))
    })?)
}
