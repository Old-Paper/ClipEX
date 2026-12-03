// 职责：从在线库索引分组查找重复候选，仅返回有限数量的组。
// 输入：匹配模式、可选库范围、分页参数及 SQLite 索引。
// 输出：相对路径、素材标识和分组依据，不读取磁盘原件。
use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{invalid_args, scoped_roots, validate_relative};
use crate::{db::AppDb, identity::validate_uuid, models::IpcError};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Hash,
    SizeDuration,
    NamePattern,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Args {
    mode: Mode,
    root_id: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Asset {
    asset_id: String,
    relative_path: String,
    size: u64,
    duration: Option<f64>,
}

fn normalized_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let (mut stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    loop {
        let old = stem;
        stem = stem.strip_prefix("copy of ").unwrap_or(stem);
        for suffix in [" - 副本", "副本", " copy"] {
            stem = stem.strip_suffix(suffix).unwrap_or(stem).trim_end();
        }
        if let Some((base, number)) = stem.strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                stem = base.trim_end();
            }
        }
        if old == stem {
            break;
        }
    }
    format!("{stem}.{extension}")
}

pub(super) fn find(db: &AppDb, data: &Path, args: Args) -> Result<Value, IpcError> {
    let limit = args.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) || args.offset > 10_000 {
        return Err(invalid_args());
    }
    let roots = scoped_roots(db, data, args.root_id.as_deref())?;
    let scope = json!(roots.iter().map(|r| &r.root_id).collect::<Vec<_>>()).to_string();
    let mut groups: BTreeMap<String, Vec<Asset>> = BTreeMap::new();
    let mut missing_hash = 0usize;
    db.read(|conn| {
        let mut query = conn.prepare(
            "SELECT a.asset_id,l.rel_path,a.size_bytes,m.duration_ms,a.fingerprint
            FROM locations l JOIN assets a USING(asset_id) LEFT JOIN media_meta m USING(asset_id)
            WHERE l.missing=0 AND l.root_id IN (SELECT value FROM json_each(?1))
            ORDER BY a.size_bytes,m.duration_ms,a.asset_id",
        )?;
        let mut rows = query.query([&scope])?;
        let mut anchor = None;
        while let Some(row) = rows.next()? {
            let asset_id: String = row.get(0)?;
            let relative_path: String = row.get(1)?;
            if validate_uuid(&asset_id).is_err()
                || relative_path.is_empty()
                || validate_relative(&relative_path).is_err()
            {
                continue;
            }
            let size: u64 = row.get(2)?;
            let ms: Option<u64> = row.get(3)?;
            let key = match args.mode {
                Mode::Hash => {
                    let fp: String = row.get(4)?;
                    if fp.trim().is_empty() || fp == crate::db::enrichment::PENDING_FINGERPRINT {
                        missing_hash += 1;
                        continue;
                    }
                    format!("{size}:{fp}")
                }
                Mode::SizeDuration => {
                    let Some(duration) = ms else {
                        continue;
                    };
                    let (s, start) = anchor.unwrap_or((size, duration));
                    let start = if size != s || duration.saturating_sub(start) >= 50 {
                        duration
                    } else {
                        start
                    };
                    anchor = Some((size, start));
                    format!("{size}:{start}")
                }
                Mode::NamePattern => normalized_name(&relative_path),
            };
            groups.entry(key).or_default().push(Asset {
                asset_id,
                relative_path,
                size,
                duration: ms.map(|v| v as f64 / 1000.0),
            });
        }
        Ok(())
    })?;
    groups.retain(|_, assets| assets.len() > 1);
    let total = groups.len();
    let groups: Vec<_> = groups
        .into_iter()
        .skip(args.offset)
        .take(limit)
        .map(|(key, assets)| json!({"key":key,"assets":assets}))
        .collect();
    Ok(json!({"groups":groups,"total":total,"skipped_no_hash":missing_hash}))
}
